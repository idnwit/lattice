//! Applying reconciliation actions: scoped starts, package replacement,
//! pane creation, and closes.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use lattice_app_package::{InstanceMode, PackageId};
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::{AppHostError, CloseError, CreateError};
use crate::package::DesiredPackage;
use crate::reconcile::{
    Actual, ActualInstance, CloseRefusal, CreateRefusal, HostAction, ProjectId, desired, pane_iid,
    plan, plan_create, plan_last_placement_closed,
};
use crate::slot::{InstanceShape, InstanceSlot};

use super::{AppHost, PendingClose};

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

    /// Closes a pane-mode instance whose last placement closed (IM-12).
    ///
    /// Scoped instances keep running (IM-22); the applied action, if any,
    /// is returned.
    ///
    /// # Errors
    ///
    /// The creation-fact store write or `/instances` commit failed; the
    /// store and directory are then unchanged (IDR-12, IDR-13).
    pub fn last_placement_closed(
        &mut self,
        iid: &InstanceId,
    ) -> Result<Option<HostAction>, AppHostError> {
        let Some(action) = plan_last_placement_closed(&self.actual_instances(), iid) else {
            return Ok(None);
        };
        if let Err(error) = self.close_instance(iid) {
            self.pending_closes
                .insert(iid.as_str().to_owned(), PendingClose::LastPlacement);
            return Err(error);
        }
        Ok(Some(action))
    }

    /// Retries every pending close whose earlier store write or directory
    /// commit failed; a last-placement close whose instance still has a
    /// placement is cancelled (IM-12, IDR-23), while an explicit finish
    /// close is always retried (IR-17). Returns how many closes remain
    /// pending.
    pub fn retry_pending_closes(&mut self, is_attached: impl Fn(&InstanceId) -> bool) -> usize {
        let pending: Vec<(InstanceId, PendingClose)> = self
            .pending_closes
            .iter()
            .filter_map(|(iid, reason)| InstanceId::new(iid).map(|id| (id, *reason)))
            .collect();
        let mut remaining: usize = 0;
        for (iid, reason) in pending {
            self.pending_closes.remove(iid.as_str());
            if reason == PendingClose::LastPlacement && is_attached(&iid) {
                continue;
            }
            if let Err(error) = self.close_instance(&iid) {
                self.host_error = Some(error);
                self.pending_closes.insert(iid.as_str().to_owned(), reason);
                remaining = remaining.saturating_add(1);
            }
        }
        remaining
    }

    /// Whether any failed close awaits a retry (IDR-20).
    pub fn has_pending_closes(&self) -> bool {
        !self.pending_closes.is_empty()
    }

    /// Commits an explicit close of one pane-mode instance (IR-13): the
    /// directory record shows phase `closing` (IR-16). A close of an
    /// instance already `closing` succeeds without a commit (IR-18).
    ///
    /// The runner and state stream stay until [`Self::finish_close`]
    /// completes the close, so a caller can answer between the two (IR-17).
    pub fn begin_pane_close(&mut self, iid: &str) -> Result<InstanceId, CloseError> {
        let unknown = CloseError::Refused(CloseRefusal::UnknownInstance);
        let iid = InstanceId::new(iid).ok_or_else(|| unknown.clone())?;
        let slot = self.instances.get(iid.as_str()).ok_or(unknown)?;
        if slot.shape.mode != InstanceMode::Pane {
            return Err(CloseError::Refused(CloseRefusal::NotPaneMode));
        }
        if slot.phase == InstancePhase::Closing {
            return Ok(iid);
        }
        self.remove_pane_fact(&iid).map_err(CloseError::Host)?;
        if let Err(error) = self.mark_closing(&iid) {
            if let Err(rollback) = self.rollback_persisted_facts() {
                return Err(CloseError::Host(rollback));
            }
            return Err(CloseError::Host(AppHostError::Owner(error)));
        }
        Ok(iid)
    }

    /// Completes a close begun by [`Self::begin_pane_close`]: commits the
    /// record removal, then retires the runner and state-stream incarnation
    /// (IR-17, ID-5, SP-104). Does nothing unless the instance is `closing`.
    ///
    /// # Errors
    ///
    /// The removal `/instances` commit failed; the closing slot and stream
    /// stay consistent with the unchanged directory.
    pub fn finish_close(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let closing = self
            .instances
            .get(iid.as_str())
            .is_some_and(|slot| slot.phase == InstancePhase::Closing);
        if !closing {
            return Ok(());
        }
        if let Err(error) = self.commit_removal(iid) {
            let error = AppHostError::Owner(error);
            self.pending_closes
                .insert(iid.as_str().to_owned(), PendingClose::Finish);
            self.host_error = Some(error.clone());
            return Err(error);
        }
        self.retire_instance(iid);
        Ok(())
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
                let (app_id, mut shape) = self
                    .instances
                    .get(iid.as_str())
                    .map(|slot| (slot.app_id.clone(), slot.shape.clone()))
                    .ok_or_else(|| AppHostError::UnknownInstance {
                        iid: iid.as_str().to_owned(),
                    })?;
                let package = self.wiring(&app_id, *package)?;
                shape.reconciled = Some(package.id());
                shape.extension_points = package.manifest().extension_points().to_vec();
                // PP-20, ID-35, ID-37: the old runner and stream incarnation
                // retire, and the same iid restarts on the new package.
                let previous = self.instances.remove(iid.as_str());
                self.owner.remove_stream(&instance_state_stream_name(iid));
                let incarnation = incarnations().get();
                let outcome =
                    self.start_slot(package.runtime(), iid.clone(), incarnation, shape, false);
                if let Some(previous) =
                    previous.filter(|_| !self.instances.contains_key(iid.as_str()))
                {
                    self.keep_failed_after_replace(iid, previous);
                }
                outcome
            }
            HostAction::Start {
                iid,
                app_id,
                package,
                mode,
                project,
            } => {
                let package = self.wiring(app_id, *package)?;
                let shape = InstanceShape {
                    mode: *mode,
                    project: project.clone(),
                    extension_points: package.manifest().extension_points().to_vec(),
                    params: String::new(),
                    reconciled: Some(package.id()),
                };
                let incarnation = incarnations().get();
                let persist = *mode == InstanceMode::Pane;
                self.start_slot(package.runtime(), iid.clone(), incarnation, shape, persist)
            }
        }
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

    /// Commits phase `closing`, retires the runner and state stream, then
    /// commits the record removal (IR-16, IR-17, ID-5, IDR-12).
    ///
    /// A failed fact deletion leaves both the store and the instance
    /// unchanged (IDR-12). If neither the `closing` commit nor the removal
    /// commit succeeded, the fact deletion is rolled back and the commit
    /// error returned, keeping the slot and stream unchanged (IDR-13).
    fn close_instance(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let Some(slot) = self.instances.get(iid.as_str()) else {
            return Ok(());
        };
        let was_closing = slot.phase == InstancePhase::Closing;
        let pane = slot.shape.mode == InstanceMode::Pane;
        let mut closing_committed = was_closing;
        let mut fact_deleted = false;
        if !was_closing {
            self.remove_pane_fact(iid)?;
            fact_deleted = pane;
            if self.mark_closing(iid).is_ok() {
                closing_committed = true;
            }
        }
        if let Err(error) = self.commit_removal(iid) {
            if !closing_committed
                && fact_deleted
                && let Err(rollback) = self.rollback_persisted_facts()
            {
                return Err(rollback);
            }
            return Err(AppHostError::Owner(error));
        }
        self.retire_instance(iid);
        Ok(())
    }

    /// Commits phase `closing` for a present instance, then marks the slot,
    /// so a failed commit leaves the slot and the record unchanged (IR-16).
    /// An instance already `closing` commits nothing (IR-18).
    fn mark_closing(&mut self, iid: &InstanceId) -> Result<(), lattice_sync_owner::OwnerError> {
        let key = iid.as_str();
        if self
            .instances
            .get(key)
            .is_none_or(|slot| slot.phase == InstancePhase::Closing)
        {
            return Ok(());
        }
        let projection = self.directory_projection_with(Some((key, InstancePhase::Closing)));
        self.commit_directory_projection(projection)?;
        if let Some(slot) = self.instances.get_mut(key) {
            slot.phase = InstancePhase::Closing;
        }
        Ok(())
    }

    /// Commits the directory projection without `iid` (ID-5).
    fn commit_removal(&mut self, iid: &InstanceId) -> Result<(), lattice_sync_owner::OwnerError> {
        let projection = self.directory_projection_without(iid.as_str());
        self.commit_directory_projection(projection)
    }

    /// Keeps the retired slot as `failed` when the replacement never
    /// committed its `starting` record, so the directory record that still
    /// names this `iid` always has an instance behind it.
    fn keep_failed_after_replace(&mut self, iid: &InstanceId, mut previous: InstanceSlot) {
        previous.runner = None;
        previous.committed_state.clear();
        previous.phase = InstancePhase::Failed;
        self.instances.insert(iid.as_str().to_owned(), previous);
        if let Err(error) = self.commit_directory() {
            self.directory_error = Some(error);
        }
    }

    /// Drops the slot and its runner and retires the state stream
    /// incarnation, without a directory commit.
    fn retire_instance(&mut self, iid: &InstanceId) {
        self.instances.remove(iid.as_str());
        self.owner.remove_stream(&instance_state_stream_name(iid));
    }
}
