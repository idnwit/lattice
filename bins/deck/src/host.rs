//! Deck side of the binary: the `DeckSession` owner on the GPUI main thread.
//!
//! The session lives in a GPUI entity. Its driver tasks run on GPUI's
//! background executor; one foreground task waits on `DeckSession::ready`,
//! pumps, and pushes each changed frame into the `DeckView`. A second one
//! follows the worker connection (RC of `docs/specs/ui/06-reconnect.md`),
//! and a third the core status of the worker peer.

use std::error::Error;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::task::Poll;
use std::thread;
use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, WeakEntity};
use lattice_app_package::Package;
use lattice_deck_gpui::{DeckView, Delivery, InputSink, SinkReply};
use lattice_deck_model::{DeckModel, LinkState, ShellFrame, ShellInput, WorkerConfig, WorkerId};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, DeckSession, DeckTask, ViewerPackages,
};
use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};
use lattice_node::PeerStatus;
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use tokio::sync::{mpsc, oneshot};

use crate::fixtures;
use crate::link::{Connection, present};
use crate::uplink::{self, Uplink};

/// Pending pump-loop wakeups; one covers any number of inputs.
const KICK_QUEUE_LEN: usize = 1;

/// The worker binding (RC-16): the model alone before the first
/// connection, then one session rebuilt on every new connection.
struct Unbound {
    model: DeckModel,
    viewers: Option<ViewerPackages>,
}

enum Binding<C> {
    Unbound(Box<Unbound>),
    Bound(Box<DeckSession<C>>),
}

/// Owner of the deck session and the handle of the view it feeds.
pub(crate) struct DeckHost<C: ReliableConn> {
    binding: Binding<C>,
    worker: WorkerId,
    title: String,
    relay_host: String,
    connection: Connection,
    status: Option<PeerStatus>,
    /// Methods the worker calls on the deck: `pkg.get` (PP-74).
    pub(crate) methods: Rc<MethodRouter<C::Send>>,
    view: Option<WeakEntity<DeckView>>,
    /// The frame last handed to the view.
    shown: ShellFrame,
    kick: Option<mpsc::Sender<()>>,
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// An unbound deck for `worker` that embeds the demo package (PP-22) and
    /// shows the fixture workspace; `relay_host` names a relay path (FB-4).
    ///
    /// # Errors
    ///
    /// The engine, the embedded package, or the fixture is invalid.
    pub(crate) fn new(
        worker: WorkerId,
        title: impl Into<String>,
        relay_host: impl Into<String>,
    ) -> Result<Self, Box<dyn Error>> {
        let title = title.into();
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
        let link = LinkState::Connecting;
        model.upsert_worker(WorkerConfig::new(worker.clone(), title.clone(), link));
        model.ingest_workspace(&worker, &fixtures::workspace())?;
        Ok(Self {
            shown: model.shell_frame(),
            binding: Binding::Unbound(Box::new(Unbound {
                model,
                viewers: Some(viewers),
            })),
            worker,
            title,
            relay_host: relay_host.into(),
            connection: Connection::Dialing,
            status: None,
            methods: Rc::new(methods),
            view: None,
            kick: None,
        })
    }

    /// The frame last handed to the view.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> &ShellFrame {
        &self.shown
    }

    /// Whether a session is bound to a connection.
    #[cfg(test)]
    pub(crate) fn is_bound(&self) -> bool {
        matches!(self.binding, Binding::Bound(_))
    }

    fn frame(&self) -> ShellFrame {
        match &self.binding {
            Binding::Unbound(unbound) => unbound.model.shell_frame(),
            Binding::Bound(session) => session.frame(),
        }
    }

    /// Routes one input and pumps, so its queued intents start at once.
    pub(crate) fn input(
        &mut self,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> (Delivery, ShellFrame) {
        let Binding::Bound(session) = &mut self.binding else {
            // No binding yet: nothing can deliver the input (RC-16).
            return (Delivery::Refused, self.shown.clone());
        };
        // A refusal is recorded as the instance's notice inside the frame.
        let delivery = match session.input(input) {
            Ok(_) => Delivery::Accepted,
            Err(_) => Delivery::Refused,
        };
        session.pump();
        self.spawn_tasks(cx);
        self.kick();
        // The view shows this frame from the sink reply.
        self.shown = self.frame();
        (delivery, self.shown.clone())
    }

    /// Applies available sync frames and call outcomes; pushes a changed frame.
    fn step(&mut self, cx: &mut Context<Self>) {
        let Binding::Bound(session) = &mut self.binding else {
            return;
        };
        let changed = session.pump();
        self.spawn_tasks(cx);
        if changed {
            self.show(cx);
        }
    }

    /// Binds the session to a new connection: the first creates it, every
    /// later one rebuilds it (RC rebuild steps).
    pub(crate) fn bind(&mut self, rpc: RpcConn<C>, cx: &mut Context<Self>) {
        self.connection = Connection::Open;
        let link = self.link();
        match &mut self.binding {
            Binding::Bound(session) => session.rebind(rpc),
            Binding::Unbound(unbound) => {
                let Some(viewers) = unbound.viewers.take() else {
                    return;
                };
                let mut session = DeckSession::new_with_manual_workspace(
                    rpc,
                    self.worker.clone(),
                    self.title.clone(),
                    link,
                    viewers,
                );
                if let Err(error) = session.ingest_workspace(&fixtures::workspace()) {
                    eprintln!("lattice-deck: fixture workspace refused: {error}");
                }
                self.binding = Binding::Bound(Box::new(session));
            }
        }
        self.relink(cx);
        self.spawn_tasks(cx);
        self.kick();
    }

    /// Records a connection change and shows the link it implies.
    pub(crate) fn set_connection(&mut self, connection: Connection, cx: &mut Context<Self>) {
        self.connection = connection;
        self.relink(cx);
    }

    /// Records a core status change and shows the link it implies.
    pub(crate) fn set_status(&mut self, status: Option<PeerStatus>, cx: &mut Context<Self>) {
        self.status = status;
        self.relink(cx);
    }

    fn link(&self) -> LinkState {
        present(self.connection, self.status, &self.relay_host)
    }

    fn relink(&mut self, cx: &mut Context<Self>) {
        let link = self.link();
        // The worker is always known to its own model.
        drop(match &mut self.binding {
            Binding::Unbound(unbound) => unbound.model.set_link(&self.worker, link),
            Binding::Bound(session) => session.set_link(link),
        });
        self.show(cx);
    }

    fn spawn_tasks(&mut self, cx: &mut Context<Self>) {
        let Binding::Bound(session) = &mut self.binding else {
            return;
        };
        for task in session.take_tasks() {
            cx.background_executor().spawn(task).detach();
        }
    }

    /// Makes the pump loop poll `DeckSession::ready` again: a pump outside
    /// the loop may start a call or consume a source whose wakeup the loop's
    /// last poll registered.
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

    /// Polls the bound session's wakeup; an unbound deck waits for a kick.
    fn poll_ready(&mut self, task: &mut std::task::Context<'_>) -> Poll<()> {
        match &mut self.binding {
            Binding::Bound(session) => pin!(session.ready()).poll(task),
            Binding::Unbound(_) => Poll::Pending,
        }
    }
}

/// A viewer fetch deadline (PP-68) on its own thread: session tasks run on
/// GPUI's executor, which has no timer reachable before the app starts.
///
/// Dropping the future, as a finished fetch does, ends the thread at once.
fn sleep(duration: Duration) -> DeckTask {
    let (done, fired) = oneshot::channel::<()>();
    let (cancel, cancelled) = sync_channel::<()>(0);
    let spawned = thread::Builder::new()
        .name("fetch-deadline".to_owned())
        .spawn(move || {
            if cancelled.recv_timeout(duration) == Err(RecvTimeoutError::Timeout) {
                // A dropped receiver means the fetch already finished.
                done.send(()).ok();
            }
        });
    Box::pin(async move {
        // Held until the deadline fires or the fetch drops this future.
        let _cancel = cancel;
        // Without a timer thread the deadline never fires; the fetch then
        // ends only with its call.
        if spawned.is_err() || fired.await.is_err() {
            std::future::pending::<()>().await;
        }
    })
}

/// Moves `host` into an entity and starts its pump loop, its connection
/// follower over `uplink`, and its core status follower.
pub(crate) fn start<C>(host: DeckHost<C>, uplink: Uplink<C>, cx: &mut App) -> Entity<DeckHost<C>>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let (kick, mut kicked) = mpsc::channel(KICK_QUEUE_LEN);
    let host = cx.new(|_| DeckHost {
        kick: Some(kick),
        ..host
    });
    let pumped = host.clone();
    cx.spawn(async move |cx| {
        loop {
            poll_fn(|task| {
                if kicked.poll_recv(task).is_ready() {
                    return Poll::Ready(());
                }
                // `ready` is cancel-safe, so a fresh future per poll loses nothing.
                pumped.update(cx, |host, _| host.poll_ready(task))
            })
            .await;
            pumped.update(cx, DeckHost::step);
        }
    })
    .detach();
    uplink::follow(&host, uplink, cx);
    host
}

/// Builds the `DeckView` over `host` and registers it as the frame target.
pub(crate) fn deck_view<C>(host: &Entity<DeckHost<C>>, cx: &mut Context<DeckView>) -> DeckView
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    let weak = cx.weak_entity();
    let frame = host.update(cx, |host, _| {
        host.view = Some(weak);
        host.shown = host.frame();
        host.shown.clone()
    });
    let routed = host.clone();
    let sink: InputSink = Rc::new(move |input, cx| {
        let (delivery, frame) = routed.update(cx, |host, cx| host.input(input, cx));
        SinkReply {
            delivery,
            frame: Some(frame),
        }
    });
    DeckView::new(frame, sink)
}
