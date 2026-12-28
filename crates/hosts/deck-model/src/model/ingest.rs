//! Confirmed stream snapshot ingestion and the project-tree projection.

use lattice_sync_state::Node;

use super::DeckModel;
use crate::error::DeckModelError;
use crate::extract::{extract_directory, extract_projects, extract_workspace};
use crate::projects::{ProjectTree, project_tree};
use crate::types::WorkerId;

impl DeckModel {
    /// Ingests one validated `/workspace` snapshot for `worker`.
    ///
    /// The snapshot is still validated at this boundary because the model is a
    /// fail-closed host boundary; invalid input preserves the prior snapshot.
    pub fn ingest_workspace(
        &mut self,
        worker: &WorkerId,
        root: &Node,
    ) -> Result<(), DeckModelError> {
        let extracted = extract_workspace(root)?;
        let model = self.worker_mut(worker)?;
        model.workspace = extracted;
        model.normalize_selection();
        self.reconcile_windows(worker);
        self.reconcile_workspace_confirmations(worker);
        Ok(())
    }

    /// Ingests one validated `/projects` snapshot for `worker`.
    ///
    /// The confirmed-replica read path replaces the project map only as a
    /// whole. Invalid input is rejected before mutation and preserves the
    /// prior snapshot, exactly like workspace and directory ingestion.
    pub fn ingest_projects(
        &mut self,
        worker: &WorkerId,
        root: &Node,
    ) -> Result<(), DeckModelError> {
        let extracted = extract_projects(root)?;
        let model = self.worker_mut(worker)?;
        model.projects = extracted;
        model.projects_confirmed = true;
        let known = &model.projects;
        model
            .session_creates
            .retain(|project, state| known.contains_key(project) || state.pending());
        self.reconcile_destructive(worker, true);
        Ok(())
    }

    fn reconcile_workspace_confirmations(&mut self, worker: &WorkerId) {
        self.reconcile_destructive(worker, false);
    }

    /// Ingests one validated `/instances` snapshot for `worker`.
    ///
    /// Invalid input preserves the prior snapshot. Viewer baselines and notices
    /// of instances that left the directory are discarded (FB-15), which also
    /// bounds both maps by the directory.
    pub fn ingest_directory(
        &mut self,
        worker: &WorkerId,
        root: &Node,
    ) -> Result<(), DeckModelError> {
        let extracted = extract_directory(root)?;
        let worker = self.worker_mut(worker)?;
        worker.viewers.retain(|id, _| extracted.contains_key(id));
        worker.notices.retain(|id, _| extracted.contains_key(id));
        worker.directory = extracted;
        Ok(())
    }

    /// Whether at least one confirmed `/projects` snapshot has been ingested
    /// for `worker`.
    ///
    /// PS-7's empty state is confirmed-empty, not merely the initial absence
    /// of rows. The tree UI uses this bit to distinguish those cases before
    /// the first snapshot arrives.
    pub fn projects_confirmed(&self, worker: &WorkerId) -> bool {
        self.workers
            .get(worker)
            .is_some_and(|worker| worker.projects_confirmed)
    }

    /// Render-independent project tree of one worker.
    ///
    /// Known projects order by their unique `created` ordinal and include
    /// zero-session projects. Sessions group in `/workspace` order; a session
    /// whose project is absent groups under a synthetic row carrying that
    /// project id after every known project (PS-19).
    pub fn project_tree(&self, worker: &WorkerId) -> Option<ProjectTree> {
        self.workers
            .get(worker)
            .map(|worker| project_tree(&worker.projects, &worker.workspace))
    }
}
