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
mod projects;
mod sessions;
mod start;
#[cfg(test)]
mod test_support;
mod workers;

use projects::PendingProjectCreate;
use sessions::PendingSessionCreate;
pub(crate) use start::{deck_view, start};
use workers::WorkerBinding;

use std::collections::BTreeMap;
use std::error::Error;
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;

use gpui::{Context, WeakEntity};
use lattice_app_package::Package;
use lattice_deck_gpui::{DeckView, Delivery};
use lattice_deck_model::{
    ChromeInput, DeckInputError, DeckModel, InputRoute, LinkState, ShellFrame, ShellInput, WorkerId,
};
use lattice_deck_session::{AppSchema, CompileViewer, DeckPackages, DeckSession, ViewerPackages};
use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};
use lattice_link_contract::NodeId;
use lattice_node::PeerStatus;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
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
    io: Box<dyn DeckIo<C>>,
    workers: BTreeMap<WorkerId, WorkerBinding<C>>,
    relay_host: String,
    /// Methods the worker calls on the deck: `pkg.get` (PP-74).
    pub(crate) methods: Rc<MethodRouter<C::Send>>,
    view: Option<WeakEntity<DeckView>>,
    /// The frame last handed to the view.
    shown: ShellFrame,
    kick: Option<mpsc::Sender<()>>,
    /// In-flight `project.create` calls, one per target worker.
    project_create: BTreeMap<WorkerId, PendingProjectCreate>,
    /// In-flight `workspace.session.create` calls, one per worker and project.
    session_create: BTreeMap<(WorkerId, String), PendingSessionCreate>,
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// An unbound deck over `io` with every pinned worker in the rail and
    /// `selected` active as a peer id, when given.
    ///
    /// `relay_host` names a relay path (FB-4). The host embeds the demo
    /// package (PP-22) and starts with an empty model; workers fill it from
    /// their confirmed replicas.
    ///
    /// # Errors
    ///
    /// The engine or the embedded package is invalid, or `selected` is not
    /// among `workers`.
    pub(crate) fn new(
        io: Box<dyn DeckIo<C>>,
        workers: Vec<PinnedWorker>,
        selected: Option<NodeId>,
        relay_host: impl Into<String>,
    ) -> Result<Self, Box<dyn Error>> {
        let relay_host = relay_host.into();
        let engine = WasmEngine::new(EngineLimits::default())?;
        let compile: CompileViewer = Arc::new(move |module: &[u8]| {
            let viewer = engine.compile_viewer(module).ok()?;
            Some(Arc::new(viewer) as _)
        });
        let embedded = DeckPackages::new([&Package::decode(PACKAGE_BYTES)?]);
        let mut methods = MethodRouter::new();
        embedded.register(&mut methods);
        let mut viewers = ViewerPackages::new(compile, Box::new(sleep), embedded);
        viewers.register_schema(
            APP_ID,
            AppSchema {
                schema_version: SCHEMA_VERSION,
                registry: demo_registry,
            },
        );
        let mut model = DeckModel::default();
        let bindings = workers::initial_bindings(&mut model, workers, selected)?;
        let shown = model.shell_frame();
        Ok(Self {
            shown,
            model,
            viewers,
            io,
            workers: bindings,
            relay_host,
            methods: Rc::new(methods),
            view: None,
            kick: None,
            project_create: BTreeMap::new(),
            session_create: BTreeMap::new(),
        })
    }

    fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// Routes one input, pumps every session, and returns the next frame.
    pub(crate) fn input(
        &mut self,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> (Delivery, ShellFrame) {
        let delivery = match input {
            ShellInput::Chrome(chrome) => self.chrome_input(chrome, cx),
            ShellInput::Viewer(input) => self.viewer_input(ShellInput::Viewer(input)),
        };
        let _changed = self.pump_sessions();
        self.spawn_tasks(cx);
        self.kick();
        // The view shows this frame from the sink reply.
        self.shown = self.frame();
        (delivery, self.shown.clone())
    }

    fn chrome_input(&mut self, chrome: ChromeInput, cx: &mut Context<Self>) -> Delivery {
        let session_worker = match &chrome {
            ChromeInput::SubmitSessionCreate { worker, .. } => Some(worker.clone()),
            _ => None,
        };
        let chrome = match self.model.route_input(ShellInput::Chrome(chrome)) {
            Ok(InputRoute::Chrome(chrome)) => chrome,
            Ok(InputRoute::Viewer { .. }) => return Delivery::Refused,
            Err(error) => {
                if matches!(error, DeckInputError::LinkUnusable)
                    && let Some(worker) = session_worker
                {
                    tracing::warn!(
                        worker = %worker,
                        code = sessions::OFFLINE_CODE,
                        "session create refused"
                    );
                }
                return Delivery::Refused;
            }
        };
        match chrome {
            ChromeInput::SubmitAddWorkerPayload { payload } => self.submit_add_worker(&payload, cx),
            ChromeInput::CopyAddWorkerDeckPayload => self.copy_deck_payload(cx),
            ChromeInput::SubmitProjectCreate(fields) => self.submit_project_create(fields, cx),
            ChromeInput::SubmitSessionCreate { worker, project } => {
                self.submit_session_create(worker, project, cx)
            }
            _ => Delivery::Accepted,
        }
    }

    fn viewer_input(&mut self, input: ShellInput) -> Delivery {
        let Self { model, workers, .. } = self;
        let Some(worker) = model.active_worker().cloned() else {
            return Delivery::Refused;
        };
        let Some(binding) = workers.get_mut(&worker) else {
            return Delivery::Refused;
        };
        let Some(session) = binding.session.as_mut() else {
            return Delivery::Refused;
        };
        match session.input(model, input) {
            Ok(_) => Delivery::Accepted,
            Err(_) => Delivery::Refused,
        }
    }

    /// Applies available sync frames and call outcomes of every session;
    /// pushes a changed frame.
    fn step(&mut self, cx: &mut Context<Self>) {
        let mut changed = self.pump_sessions();
        self.spawn_tasks(cx);
        changed |= self.finish_project_create();
        changed |= self.finish_session_create();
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
        // An in-flight call on the old connection never resumes; its outcome
        // is unknown (conservative), and the dialog stops waiting.
        let _failed = self.fail_project_create_for(&worker, projects::OUTCOME_UNKNOWN_CODE);
        let _failed = self.fail_session_create_for(&worker, sessions::OUTCOME_UNKNOWN_CODE);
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
            return;
        };
        binding.connection = connection;
        if self.link_of(&worker).is_some_and(|link| !link.usable()) {
            let _failed = self.fail_project_create_for(&worker, projects::OUTCOME_UNKNOWN_CODE);
            let _failed = self.fail_session_create_for(&worker, sessions::OUTCOME_UNKNOWN_CODE);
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
            return;
        };
        binding.status = status;
        if self.link_of(&worker).is_some_and(|link| !link.usable()) {
            let _failed = self.fail_project_create_for(&worker, projects::OUTCOME_UNKNOWN_CODE);
            let _failed = self.fail_session_create_for(&worker, sessions::OUTCOME_UNKNOWN_CODE);
        }
        self.relink(&worker, cx);
    }

    fn link_of(&self, worker: &WorkerId) -> Option<LinkState> {
        let binding = self.workers.get(worker)?;
        Some(present(
            binding.connection,
            binding.status,
            &self.relay_host,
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
        ready |= self.poll_session_create(task);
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
