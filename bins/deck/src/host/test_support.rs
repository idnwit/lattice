//! Test-only inspection and confirmed-state hooks of the deck host.

use std::task::Waker;

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{AppPickerEntry, DeckModel, ShellFrame, ShellInput, WindowKey, WorkerId};
use lattice_deck_session::{CreateId, CreateState};
use lattice_reliable_contract::ReliableConn;

use super::DeckHost;

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    /// One turn of the pump loop, for tests that run a host without it.
    pub(crate) fn pump_once(&mut self, cx: &mut Context<Self>)
    where
        C::Send: 'static,
    {
        // Finished jobs are collected by the readiness poll. No wakeup is
        // needed: the test calls again.
        let _ready = self.poll_ready(&mut std::task::Context::from_waker(Waker::noop()));
        self.step(cx);
    }

    /// The frame of the main window.
    pub(crate) fn shown(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// Routes one input of the main window.
    pub(crate) fn main_input(
        &mut self,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> (Delivery, ShellFrame)
    where
        C::Send: 'static,
    {
        let (delivery, frame) = self.input(&WindowKey::Main, input, cx);
        (delivery, frame.expect("the main window is always open"))
    }

    /// The model, for the state of detached windows.
    pub(crate) fn model(&mut self) -> &mut DeckModel {
        &mut self.model
    }

    /// Routes one input of `window` and shows its reply, as its view does.
    pub(crate) fn window_input(
        &mut self,
        window: &WindowKey,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> Delivery
    where
        C::Send: 'static,
    {
        let (delivery, frame) = self.input(window, input, cx);
        if let (Some(view), Some(frame)) = (self.view(window), frame) {
            view.update(cx, |view, cx| view.set_frame(frame, cx));
        }
        delivery
    }

    /// Ingests a confirmed `/workspace` snapshot and shows it, as a pump does.
    pub(crate) fn test_sync_workspace(
        &mut self,
        worker: &WorkerId,
        root: &lattice_sync_state::Node,
        cx: &mut Context<Self>,
    ) where
        C::Send: 'static,
    {
        self.test_ingest_workspace(worker, root);
        self.show(cx);
    }

    /// Whether the active worker has a session bound to a connection.
    pub(crate) fn is_bound(&self) -> bool {
        self.model
            .active_worker()
            .and_then(|id| self.workers.get(id))
            .is_some_and(|binding| binding.session.is_some())
    }

    /// Whether `worker` has a session bound to a connection.
    pub(crate) fn has_worker(&self, worker: &WorkerId) -> bool {
        self.workers.contains_key(worker)
    }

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

    /// Whether `worker` has an in-flight project rename or remove call.
    pub(crate) fn has_project_action(&self, worker: &WorkerId) -> bool {
        self.project_actions
            .keys()
            .any(|(owner, _)| owner == worker)
    }

    /// Whether `worker` has an in-flight workspace rename, kill, or close call.
    pub(crate) fn has_workspace_action(&self, worker: &WorkerId) -> bool {
        self.workspace_actions
            .keys()
            .any(|(owner, _)| owner == worker)
    }

    /// Picker entries supplied to the model by this host build.
    pub(crate) fn picker_entries(&self) -> Vec<AppPickerEntry> {
        self.model.picker_entries().to_vec()
    }

    /// Replaces the model's picker entries in tests.
    pub(crate) fn test_set_picker_entries(&mut self, entries: Vec<AppPickerEntry>) {
        self.model.set_picker_entries(entries);
    }

    /// Runs one pump/step pass on the host and returns the shown frame.
    pub(crate) fn test_pump(&mut self, cx: &mut gpui::Context<Self>) -> ShellFrame {
        self.step(cx);
        self.shown()
    }

    /// Whether `worker` has an in-flight picker creation sequence.
    pub(crate) fn has_picker_create(&self, worker: &WorkerId) -> bool {
        self.app_picker_create.contains_key(worker)
    }

    /// The tracked picker creation id of `worker`, for outcome checks.
    pub(crate) fn picker_create_id(&self, worker: &WorkerId) -> Option<CreateId> {
        self.app_picker_create.get(worker).copied()
    }

    /// The session-owned creation state of `id`, if retained.
    pub(crate) fn session_create_state(
        &self,
        worker: &WorkerId,
        id: CreateId,
    ) -> Option<CreateState> {
        self.workers
            .get(worker)
            .and_then(|binding| binding.session.as_ref())
            .and_then(|session| session.create_state(id))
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
    }

    /// Ingests a confirmed `/instances` snapshot into the model.
    pub(crate) fn test_ingest_directory(
        &mut self,
        worker: &WorkerId,
        root: &lattice_sync_state::Node,
    ) {
        self.model
            .ingest_directory(worker, root)
            .expect("fixture directory snapshot is valid");
    }
}
