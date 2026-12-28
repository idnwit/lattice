//! Deck side of the binary: the per-worker sessions on the GPUI main thread.
//!
//! The host owns the deck-wide `DeckModel` and `ViewerPackages` across every
//! worker and binding transition; each worker binding owns its own uplink,
//! connection state, status, and session. Sessions live in a GPUI entity.
//! Their driver tasks run on GPUI's background executor; one foreground task
//! waits on every session's cancel-safe `ready`, pumps all sessions, and
//! pushes each changed frame into the `DeckView`. A per-worker follower task
//! tracks its connection (RC of `docs/specs/ui/06-reconnect.md`) and core
//! status.

mod add_worker;
mod app_picker;
mod clipboard;
mod effects;
mod input;
mod pending;
mod projects;
mod sessions;
mod settings;
mod start;
mod tab_names;
#[cfg(test)]
mod test_support;
mod viewer_sources;
mod workers;
mod workspace_action;

use pending::PendingCall;
use projects::ProjectActionKey;
pub(crate) use start::{deck_view, start};
use workers::WorkerBinding;
use workspace_action::WorkspaceActionKey;

use std::collections::BTreeMap;
use std::error::Error;
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use gpui::{Context, WeakEntity};
use lattice_deck_gpui::{DeckView, Delivery};
use lattice_deck_model::{DeckModel, LinkState, ShellFrame, ShellInput, WorkerId};
use lattice_deck_session::{CreateId, DeckSession, ViewerPackages};
use lattice_link_contract::NodeId;
use lattice_node::PeerStatus;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_workspace::{ProjectError, WorkspaceError};
use tokio::sync::mpsc;

use crate::io::DeckIo;
use crate::link::{Connection, present};
use crate::startup::{PinnedWorker, worker_id};
use crate::uplink::Uplink;
use start::sleep;

/// Pending pump-loop wakeups; one covers any number of inputs.
const KICK_QUEUE_LEN: usize = 1;

/// Owner of the deck-wide model and every per-worker session binding.
pub(crate) struct DeckHost<C: ReliableConn> {
    model: DeckModel,
    viewers: ViewerPackages,
    settings: settings::TerminalSettings,
    io: Box<dyn DeckIo<C>>,
    workers: BTreeMap<WorkerId, WorkerBinding<C>>,
    /// The add-worker attempt in flight.
    adding: Option<add_worker::PendingAdd<C>>,
    /// Methods the worker calls on the deck: `pkg.get` (PP-74).
    pub(crate) methods: Rc<MethodRouter<C::Send>>,
    view: Option<WeakEntity<DeckView>>,
    /// The frame last handed to the view.
    shown: ShellFrame,
    kick: Option<mpsc::Sender<()>>,
    /// In-flight `project.create` calls, one per target worker.
    project_create: BTreeMap<WorkerId, PendingCall<String, ProjectError>>,
    /// In-flight `project.rename` / `project.remove` calls.
    project_actions: BTreeMap<(WorkerId, ProjectActionKey), PendingCall<(), ProjectError>>,
    /// In-flight `workspace.session.create` calls, one per worker and project.
    session_create: BTreeMap<(WorkerId, String), PendingCall<String, WorkspaceError>>,
    /// In-flight session/tab rename, kill, and close calls.
    workspace_actions: BTreeMap<(WorkerId, WorkspaceActionKey), PendingCall<(), WorkspaceError>>,
    /// In-flight app-picker creation sequence id per worker.
    app_picker_create: BTreeMap<WorkerId, CreateId>,
    /// Bounded local effect queue drained after viewer handling (EF-28).
    effect_inbox: effects::EffectInbox,
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// An unbound deck over `io` with every pinned worker in the rail and
    /// `selected` active as a peer id, when given.
    ///
    /// The host embeds the demo package (PP-22) and starts with an empty
    /// model; workers fill it from their confirmed replicas.
    ///
    /// # Errors
    ///
    /// The engine or the embedded package is invalid, or `selected` is not
    /// among `workers`.
    pub(crate) fn new(
        io: Box<dyn DeckIo<C>>,
        workers: Vec<PinnedWorker>,
        selected: Option<NodeId>,
    ) -> Result<Self, Box<dyn Error>> {
        let (effect_dispatcher, effect_inbox) = effects::channel();
        let (viewers, methods) = viewer_sources::build::<C>(Box::new(sleep), effect_dispatcher)?;
        let mut model = DeckModel::default();
        model.set_picker_entries(app_picker::picker_entries());
        let bindings = workers::initial_bindings(&mut model, workers, selected)?;
        let shown = model.shell_frame();
        Ok(Self {
            shown,
            model,
            viewers,
            settings: settings::TerminalSettings::embedded()?,
            io,
            workers: bindings,
            adding: None,
            methods,
            view: None,
            kick: None,
            project_create: BTreeMap::new(),
            project_actions: BTreeMap::new(),
            session_create: BTreeMap::new(),
            workspace_actions: BTreeMap::new(),
            app_picker_create: BTreeMap::new(),
            effect_inbox,
        })
    }

    fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// Routes one input and returns the next frame.
    ///
    /// A chrome input pumps every session; a pane input leaves synced state to
    /// the pump loop (IN-27), so a burst of keys never waits for it.
    pub(crate) fn input(
        &mut self,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> (Delivery, ShellFrame) {
        let delivery = match input {
            ShellInput::Chrome(chrome) => {
                let delivery = self.chrome_input(chrome, cx);
                let _changed = self.pump_sessions();
                delivery
            }
            ShellInput::Viewer(input) => self.viewer_input(ShellInput::Viewer(input)),
        };
        let _changed = self.finish_app_picker_create();
        self.apply_effects(cx);
        self.spawn_tasks(cx);
        self.kick();
        // The view shows this frame from the sink reply.
        self.shown = self.frame();
        (delivery, self.shown.clone())
    }

    /// Applies available sync frames and call outcomes of every session;
    /// pushes a changed frame.
    fn step(&mut self, cx: &mut Context<Self>) {
        let mut changed = self.pump_sessions();
        self.spawn_tasks(cx);
        changed |= self.finish_project_create();
        changed |= self.finish_project_actions();
        changed |= self.finish_session_create();
        changed |= self.finish_workspace_actions();
        changed |= self.finish_app_picker_create();
        self.apply_effects(cx);
        if changed {
            self.show(cx);
        }
    }

    fn pump_sessions(&mut self) -> bool {
        let Self {
            workers,
            model,
            viewers,
            ..
        } = self;
        let mut changed = false;
        for binding in workers.values_mut() {
            if let Some(session) = binding.session.as_mut() {
                changed |= session.pump(model, viewers);
            }
        }
        changed
    }

    /// Binds `peer`'s session to a new connection: the first creates it,
    /// every later one rebuilds it (RC rebuild steps).
    pub(crate) fn bind(&mut self, peer: NodeId, rpc: RpcConn<C>, cx: &mut Context<Self>) {
        let Some(worker) = worker_id(peer) else {
            return;
        };
        if !self.workers.contains_key(&worker) {
            return self.hold_connection(peer, rpc);
        }
        // An in-flight call on the old connection never resumes; its outcome
        // is unknown (conservative), and the dialog stops waiting.
        self.fail_in_flight_for(&worker);
        let Self {
            workers,
            model,
            viewers,
            ..
        } = self;
        let Some(binding) = workers.get_mut(&worker) else {
            return;
        };
        let rebound = binding.session.is_some();
        binding.connection = Connection::Open;
        match binding.session.as_mut() {
            Some(session) => session.rebind(rpc, model),
            None => {
                binding.session = Some(Box::new(DeckSession::new(rpc, worker.clone(), viewers)));
            }
        }
        tracing::info!(peer = %peer, rebound, "worker session bound");
        self.relink(&worker, cx);
        self.spawn_tasks(cx);
        self.kick();
    }

    /// Records a connection change of one worker and shows its link.
    pub(crate) fn set_connection(
        &mut self,
        peer: NodeId,
        connection: Connection,
        cx: &mut Context<Self>,
    ) {
        let Some(worker) = worker_id(peer) else {
            return;
        };
        let Some(binding) = self.workers.get_mut(&worker) else {
            return self.hold_connection_change(peer, connection);
        };
        binding.connection = connection;
        if self.link_of(&worker).is_some_and(|link| !link.usable()) {
            self.fail_in_flight_for(&worker);
        }
        self.relink(&worker, cx);
    }

    /// Records a core status change of one worker and shows its link.
    pub(crate) fn set_status(
        &mut self,
        peer: NodeId,
        status: Option<PeerStatus>,
        cx: &mut Context<Self>,
    ) {
        let Some(worker) = worker_id(peer) else {
            return;
        };
        let Some(binding) = self.workers.get_mut(&worker) else {
            return self.hold_status(peer, status);
        };
        binding.status = status;
        if self.link_of(&worker).is_some_and(|link| !link.usable()) {
            self.fail_in_flight_for(&worker);
        }
        self.relink(&worker, cx);
    }

    fn fail_in_flight_for(&mut self, worker: &WorkerId) {
        let _failed = self.fail_project_create_for(worker, projects::OUTCOME_UNKNOWN_CODE);
        let _failed = self.fail_project_actions_for(worker, projects::OUTCOME_UNKNOWN_CODE);
        let _failed = self.fail_session_create_for(worker, sessions::OUTCOME_UNKNOWN_CODE);
        let _failed = self.fail_workspace_actions_for(worker);
        let _failed = self.fail_app_picker_create_for(worker, app_picker::OUTCOME_UNKNOWN_CODE);
    }

    fn link_of(&self, worker: &WorkerId) -> Option<LinkState> {
        let binding = self.workers.get(worker)?;
        Some(present(
            binding.connection,
            binding.status,
            &binding.relay_host,
        ))
    }

    fn relink(&mut self, worker: &WorkerId, cx: &mut Context<Self>) {
        let Some(link) = self.link_of(worker) else {
            return;
        };
        // A binding exists only for a worker the model knows.
        drop(self.model.set_link(worker, link));
        self.show(cx);
    }

    fn spawn_tasks(&mut self, cx: &mut Context<Self>) {
        for binding in self.workers.values_mut() {
            let Some(session) = binding.session.as_mut() else {
                continue;
            };
            for task in session.take_tasks() {
                cx.background_executor().spawn(task).detach();
            }
        }
    }

    /// Ties the followers of `peer` to its binding.
    fn keep_followers(&mut self, peer: NodeId, followers: [gpui::Task<()>; 2]) {
        let binding = worker_id(peer).and_then(|worker| self.workers.get_mut(&worker));
        if let Some(binding) = binding {
            binding.followers = followers.into();
        }
    }

    fn initial_uplinks(&mut self) -> Vec<Uplink<C>> {
        let peers: Vec<NodeId> = self.workers.values().map(|binding| binding.peer).collect();
        peers.into_iter().map(|peer| self.io.uplink(peer)).collect()
    }

    /// Makes the pump loop poll every session's `ready` again: a pump
    /// outside the loop may start a call or consume a source whose wakeup
    /// the loop's last poll registered.
    fn kick(&self) {
        if let Some(kick) = &self.kick {
            // `Full`: a kick is already pending, which covers this one.
            // `Closed`: the loop is gone with the app.
            kick.try_send(()).ok();
        }
    }

    /// Hands the current frame to the view when it differs from the shown one.
    fn show(&mut self, cx: &mut Context<Self>) {
        let frame = self.frame();
        if frame == self.shown {
            return;
        }
        self.shown = frame.clone();
        if let Some(view) = self.view.as_ref().and_then(WeakEntity::upgrade) {
            view.update(cx, |view, cx| view.set_frame(frame, cx));
        }
    }

    /// Polls every bound session's cancel-safe wakeup; workers without a
    /// session wait for a kick.
    fn poll_ready(&mut self, task: &mut std::task::Context<'_>) -> Poll<()> {
        let mut ready = false;
        for binding in self.workers.values_mut() {
            if let Some(session) = binding.session.as_mut() {
                // Poll every session so each registers its waker before sleep.
                ready |= pin!(session.ready()).poll(task).is_ready();
            }
        }
        ready |= self.poll_project_create(task);
        ready |= self.poll_project_actions(task);
        ready |= self.poll_session_create(task);
        ready |= self.poll_workspace_actions(task);
        if ready {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    fn shut_down(&mut self) {
        self.io.shut_down();
    }
}
