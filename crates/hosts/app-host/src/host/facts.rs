//! Pane-mode creation-fact persistence and restart restoration
//! (`docs/specs/app_sdk/11-instance-recovery.md`).

use std::collections::BTreeSet;

use lattice_app_package::{InstanceMode, PackageId};
use lattice_workspace::{IDIR_MAX_INSTANCES, InstanceId};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::facts::{CreationFact, CreationFactSink, PaneRestore};
use crate::package::{AppPackage, DesiredPackage};
use crate::reconcile::ProjectId;
use crate::slot::{InstanceShape, InstanceSlot};

use super::AppHost;

impl AppHost {
    /// Installs the durable sink written before every `/instances` delta
    /// that changes a pane-mode creation fact (IDR-3, IDR-11, IDR-12).
    pub fn set_creation_fact_sink(&mut self, sink: Box<dyn CreationFactSink>) {
        self.fact_sink = Some(sink);
    }

    /// Records the stored facts that are still pending restoration without
    /// an `/instances` record, so later fact writes preserve them (IDR-15,
    /// IDR-17).
    pub fn set_pending_creation_facts(&mut self, facts: &[CreationFact]) {
        self.pending_facts = facts
            .iter()
            .map(|fact| (fact.iid().as_str().to_owned(), fact.clone()))
            .collect();
    }

    /// Restores one stored live pane-mode instance with its unchanged `iid`
    /// (IDR-4); an unavailable package or project enters phase `failed`
    /// (IDR-5).
    ///
    /// The creation fact is already stored, so restoration never rewrites
    /// the store; the directory record commits the start or failure.
    ///
    /// # Errors
    ///
    /// A duplicate id, the directory bound, a failed directory commit, or a
    /// failed initialization transaction after the record committed.
    pub fn restore_pane_instance(
        &mut self,
        fact: CreationFact,
        projects: &BTreeSet<ProjectId>,
        restore: PaneRestore,
    ) -> Result<(), AppHostError> {
        let project_ok = projects.contains(fact.project());
        match restore {
            PaneRestore::Start {
                package,
                incarnation,
            } if project_ok && package_matches(&package, &fact) => {
                let shape = InstanceShape {
                    mode: InstanceMode::Pane,
                    project: Some(fact.project().clone()),
                    extension_points: package.manifest().extension_points().to_vec(),
                    params: fact.params().to_owned(),
                    reconciled: Some(package.id()),
                };
                let process_using = !package.manifest().spawn().is_empty();
                let queries = package.manifest().queries().to_vec();
                self.start_slot(
                    package.runtime(),
                    fact.iid().clone(),
                    incarnation.get(),
                    shape,
                    false,
                    process_using,
                    queries,
                )
            }
            PaneRestore::Start { .. } | PaneRestore::Failed => self.restore_failed(fact),
        }
    }

    /// Writes the candidate fact set that adds the pane-mode instance being
    /// created before its `starting` directory record commits (IDR-11).
    pub(super) fn persist_added_fact(
        &mut self,
        key: &str,
        shape: &InstanceShape,
        package: &AppPackage,
    ) -> Result<(), AppHostError> {
        if shape.mode != InstanceMode::Pane {
            return Ok(());
        }
        let mut facts = self.live_pane_facts()?;
        if facts.iter().any(|fact| fact.iid().as_str() == key) {
            return Err(AppHostError::DuplicateInstance {
                iid: key.to_owned(),
            });
        }
        facts.push(slot_fact(key, &package.app_id, &package.package_id, shape)?);
        facts.sort_by(|left, right| left.iid().cmp(right.iid()));
        self.persist_facts(&facts)
    }

    /// Deletes the pane-mode instance's creation fact before a `closing` or
    /// removal directory delta commits (IDR-12). A scoped or already
    /// `closing` instance needs no deletion.
    pub(super) fn remove_pane_fact(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let Some(slot) = self.instances.get(iid.as_str()) else {
            return Ok(());
        };
        if slot.shape.mode != InstanceMode::Pane || slot.phase == InstancePhase::Closing {
            return Ok(());
        }
        let facts: Vec<CreationFact> = self
            .live_pane_facts()?
            .into_iter()
            .filter(|fact| fact.iid() != iid)
            .collect();
        self.persist_facts(&facts)
    }

    /// Restores the previous store contents after a directory commit failed
    /// past a successful store write (IDR-13). A failure of this restoring
    /// write is reported distinctly (IDR-18).
    pub(super) fn rollback_persisted_facts(&mut self) -> Result<(), AppHostError> {
        let result = self
            .live_pane_facts()
            .and_then(|facts| self.persist_facts(&facts));
        result.map_err(|_| {
            self.host_error = Some(AppHostError::CreationStoreRollback);
            AppHostError::CreationStoreRollback
        })
    }

    /// The live pane-mode creation facts derived from the host slots,
    /// excluding instances already in phase `closing`.
    fn live_pane_facts(&self) -> Result<Vec<CreationFact>, AppHostError> {
        let mut facts = self.pending_facts.clone();
        for (iid, slot) in &self.instances {
            if slot.shape.mode != InstanceMode::Pane || slot.phase == InstancePhase::Closing {
                continue;
            }
            facts.insert(
                iid.clone(),
                slot_fact(iid, &slot.app_id, &slot.package_id, &slot.shape)?,
            );
        }
        Ok(facts.into_values().collect())
    }

    fn persist_facts(&mut self, facts: &[CreationFact]) -> Result<(), AppHostError> {
        match &self.fact_sink {
            Some(sink) => sink
                .write_facts(facts)
                .map_err(|_| AppHostError::CreationStore),
            None => Ok(()),
        }
    }

    /// Inserts a restored pane-mode instance in phase `failed` (IDR-5) and
    /// commits its directory record.
    fn restore_failed(&mut self, fact: CreationFact) -> Result<(), AppHostError> {
        let key = fact.iid().as_str().to_owned();
        if self.instances.contains_key(&key) {
            return Err(AppHostError::DuplicateInstance { iid: key });
        }
        if self.instances.len() >= IDIR_MAX_INSTANCES {
            return Err(AppHostError::TooManyInstances);
        }
        let reconciled =
            PackageId::parse(fact.package_id()).map_err(|_| AppHostError::CreationFactInvalid)?;
        let shape = InstanceShape {
            mode: InstanceMode::Pane,
            project: Some(fact.project().clone()),
            extension_points: Vec::new(),
            params: fact.params().to_owned(),
            reconciled: Some(reconciled),
        };
        self.instances.insert(
            key.clone(),
            InstanceSlot {
                app_id: fact.app_id().to_owned(),
                package_id: fact.package_id().to_owned(),
                package: None,
                shape,
                incarnation: 0,
                phase: InstancePhase::Failed,
                runner: None,
                committed_state: Vec::new(),
                failure_count: 0,
                process_using: false,
                queries: Vec::new(),
                closing_mode: None,
                finish_requested: false,
            },
        );
        if let Err(error) = self.commit_directory() {
            self.instances.remove(&key);
            return Err(AppHostError::Owner(error));
        }
        Ok(())
    }
}

/// Validates the creation facts of one slot.
fn slot_fact(
    iid: &str,
    app_id: &str,
    package_id: &str,
    shape: &InstanceShape,
) -> Result<CreationFact, AppHostError> {
    let iid = InstanceId::new(iid).ok_or(AppHostError::CreationFactInvalid)?;
    let project = shape
        .project
        .clone()
        .ok_or(AppHostError::CreationFactInvalid)?;
    CreationFact::try_new(
        iid,
        app_id.to_owned(),
        package_id.to_owned(),
        shape.mode,
        project,
        shape.params.clone(),
    )
    .map_err(|_| AppHostError::CreationFactInvalid)
}

/// Whether a wired package serves exactly the recorded creation fact.
fn package_matches(package: &DesiredPackage, fact: &CreationFact) -> bool {
    let manifest = package.manifest();
    manifest.id() == fact.app_id()
        && manifest.instance_mode() == InstanceMode::Pane
        && package.id().to_string() == fact.package_id()
}
