//! Test-only inspection and confirmed-state hooks of the deck host.

use lattice_deck_model::{ShellFrame, WorkerId};
use lattice_reliable_contract::ReliableConn;

use super::DeckHost;

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// The frame last handed to the view.
    pub(crate) fn shown(&self) -> &ShellFrame {
        &self.shown
    }

    /// Whether the active worker has a session bound to a connection.
    pub(crate) fn is_bound(&self) -> bool {
        self.model
            .active_worker()
            .and_then(|id| self.workers.get(id))
            .is_some_and(|binding| binding.session.is_some())
    }

    /// Whether `worker` has a session bound to a connection.
    pub(crate) fn is_worker_bound(&self, worker: &WorkerId) -> bool {
        self.workers
            .get(worker)
            .is_some_and(|binding| binding.session.is_some())
    }

    /// Whether `worker` has an in-flight project create in the host.
    pub(crate) fn has_project_create(&self, worker: &WorkerId) -> bool {
        self.project_create.contains_key(worker)
    }

    /// Whether `worker` has an in-flight session create for `project`.
    pub(crate) fn has_session_create(&self, worker: &WorkerId, project: &str) -> bool {
        self.session_create
            .contains_key(&(worker.clone(), project.to_owned()))
    }

    /// Ingests a confirmed `/projects` snapshot into the model.
    pub(crate) fn test_ingest_projects(
        &mut self,
        worker: &WorkerId,
        root: &lattice_sync_state::Node,
    ) {
        self.model
            .ingest_projects(worker, root)
            .expect("fixture projects snapshot is valid");
        self.shown = self.frame();
    }

    /// Ingests a confirmed `/workspace` snapshot into the model.
    pub(crate) fn test_ingest_workspace(
        &mut self,
        worker: &WorkerId,
        root: &lattice_sync_state::Node,
    ) {
        self.model
            .ingest_workspace(worker, root)
            .expect("fixture workspace snapshot is valid");
        self.shown = self.frame();
    }
}
