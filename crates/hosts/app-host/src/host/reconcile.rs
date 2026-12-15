//! Applying reconciliation actions: scoped starts, package replacement,
//! pane creation, and closes.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use lattice_app_package::PackageId;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::error::{AppHostError, CreateError};
use crate::package::DesiredPackage;
use crate::reconcile::{
    Actual, ActualInstance, CreateRefusal, HostAction, ProjectId, desired, pane_iid, plan,
    plan_create,
};
use crate::slot::InstanceShape;

use super::AppHost;

/// One applied action and its host outcome.
pub type ActionOutcome = (HostAction, Result<(), AppHostError>);

impl AppHost {
    /// Replaces the desired inventory and project set, then plans and
    /// applies the reconciling actions in order (IM-15, PP-44).
    ///
    /// Each start and replace draws one fresh state-stream incarnation from
    /// `incarnations` (ID-37). The source must be random or a durable epoch,
    /// never a per-process counter: a restarted worker would reuse its
    /// values for the same streams and break SP-73. Reconciling again with the same inputs
    /// yields no actions.
    pub fn reconcile(
        &mut self,
        packages: &[DesiredPackage],
        projects: BTreeSet<ProjectId>,
        incarnations: &mut impl FnMut() -> NonZeroU64,
    ) -> Vec<ActionOutcome> {
        self.selection = desired(packages.iter().map(|p| (p.id(), p.manifest())));
        self.desired = packages
            .iter()
            .filter(|p| {
                self.selection
                    .get(p.manifest().id())
                    .is_some_and(|selected| selected.package == p.id())
            })
            .map(|p| (p.manifest().id().to_owned(), p.clone()))
            .collect();
        self.projects = projects;
        let actions = plan(&self.selection, &self.projects, &self.actual_instances());
        actions
            .into_iter()
            .map(|action| {
                let outcome = self.apply_action(&action, incarnations);
                (action, outcome)
            })
            .collect()
    }

    /// Creates one pane-mode instance on the selected package (IM-6, IR-11)
    /// with an `iid` from 128 injected random bits.
    ///
    /// A start failure after the `starting` record commits still creates
    /// the instance, in phase `failed`. Any earlier failure leaves no
    /// instance and returns the error.
    pub fn create_pane_instance(
        &mut self,
        app_id: &str,
        project: &str,
        random: [u8; 16],
        incarnation: NonZeroU64,
    ) -> Result<InstanceId, CreateError> {
        let action = plan_create(
            &self.selection,
            &self.projects,
            &self.actual_instances(),
            app_id,
            project,
            random,
        )
        .map_err(CreateError::Refused)?;
        let iid = pane_iid(random);
        let outcome = self.apply_action(&action, &mut || incarnation);
        if self.instances.contains_key(iid.as_str()) {
            return Ok(iid);
        }
        Err(match outcome {
            Err(AppHostError::TooManyInstances) => {
                CreateError::Refused(CreateRefusal::LimitReached)
            }
            Err(AppHostError::DuplicateInstance { .. }) => {
                CreateError::Refused(CreateRefusal::IidTaken)
            }
            Err(error) => CreateError::Host(error),
            Ok(()) => CreateError::Host(AppHostError::UnknownInstance {
                iid: iid.as_str().to_owned(),
            }),
        })
    }

    /// The instances under reconciliation, keyed by `iid`.
    ///
    /// Instances started by [`Self::start_instance`] are not listed.
    pub fn actual_instances(&self) -> Actual {
        self.instances
            .iter()
            .filter_map(|(key, slot)| {
                let package = slot.shape.reconciled?;
                let instance = ActualInstance {
                    app_id: slot.app_id.clone(),
                    package,
                    mode: slot.shape.mode,
                    project: slot.shape.project.clone(),
                    phase: slot.phase,
                };
                Some((InstanceId::new(key)?, instance))
            })
            .collect()
    }

    fn apply_action(
        &mut self,
        action: &HostAction,
        incarnations: &mut impl FnMut() -> NonZeroU64,
    ) -> Result<(), AppHostError> {
        match action {
            HostAction::Stop { iid, .. } => self.close_instance(iid),
            HostAction::Replace { iid, package } => {
                self.replace_action(iid, *package, incarnations)
            }
            HostAction::Start {
                iid,
                app_id,
                package,
                mode,
                project,
            } => self.start_action(iid, app_id, *package, *mode, project, incarnations),
        }
    }

    fn replace_action(
        &mut self,
        iid: &InstanceId,
        package: PackageId,
        incarnations: &mut impl FnMut() -> NonZeroU64,
    ) -> Result<(), AppHostError> {
        let (app_id, mut shape) = self
            .instances
            .get(iid.as_str())
            .map(|slot| (slot.app_id.clone(), slot.shape.clone()))
            .ok_or_else(|| AppHostError::UnknownInstance {
                iid: iid.as_str().to_owned(),
            })?;
        let package = self.wiring(&app_id, package)?;
        shape.reconciled = Some(package.id());
        shape.extension_points = package.manifest().extension_points().to_vec();
        // PP-20, ID-35, ID-37: the old runner and stream incarnation retire,
        // and the same iid restarts on the new package.
        let previous = self.instances.remove(iid.as_str());
        self.owner.remove_stream(&instance_state_stream_name(iid));
        let incarnation = incarnations().get();
        let process_using = !package.manifest().spawn().is_empty();
        let queries = package.manifest().queries().to_vec();
        let outcome = self.start_slot(
            package.runtime(),
            iid.clone(),
            incarnation,
            shape,
            false,
            process_using,
            queries,
        );
        if let Some(previous) = previous.filter(|_| !self.instances.contains_key(iid.as_str())) {
            self.keep_failed_after_replace(iid, previous);
        }
        outcome
    }

    fn start_action(
        &mut self,
        iid: &InstanceId,
        app_id: &str,
        package: PackageId,
        mode: lattice_app_package::InstanceMode,
        project: &Option<crate::reconcile::ProjectId>,
        incarnations: &mut impl FnMut() -> NonZeroU64,
    ) -> Result<(), AppHostError> {
        let package = self.wiring(app_id, package)?;
        let shape = InstanceShape {
            mode,
            project: project.clone(),
            extension_points: package.manifest().extension_points().to_vec(),
            params: String::new(),
            reconciled: Some(package.id()),
        };
        let incarnation = incarnations().get();
        let persist = mode == lattice_app_package::InstanceMode::Pane;
        let process_using = !package.manifest().spawn().is_empty();
        let queries = package.manifest().queries().to_vec();
        self.start_slot(
            package.runtime(),
            iid.clone(),
            incarnation,
            shape,
            persist,
            process_using,
            queries,
        )
    }

    /// The desired wiring of `package`, the selection for `app_id`.
    fn wiring(&self, app_id: &str, package: PackageId) -> Result<DesiredPackage, AppHostError> {
        self.desired
            .get(app_id)
            .filter(|wiring| wiring.id() == package)
            .cloned()
            .ok_or_else(|| AppHostError::UnknownPackage {
                app_id: app_id.to_owned(),
            })
    }
}
