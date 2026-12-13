//! Deck side of the binary: the `DeckSession` owner on the GPUI main thread.
//!
//! The session lives in a GPUI entity. Its driver tasks run on GPUI's
//! background executor; one foreground task waits on `DeckSession::ready`,
//! pumps, and pushes each changed frame into the `DeckView`.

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
use lattice_deck_model::{LinkPath, LinkState, ShellFrame, ShellInput, WorkerId};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, DeckSession, DeckTask, ViewerPackages,
};
use lattice_demo_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry};
use lattice_reliable_memory::{MemoryConn, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use tokio::sync::{mpsc, oneshot};

use crate::fixtures;

/// Worker id and title of the demo worker in the deck chrome.
const DEMO_WORKER: &str = "demo-worker";

/// Pending pump-loop wakeups; one covers any number of inputs.
const KICK_QUEUE_LEN: usize = 1;

/// Owner of the deck session and the handle of the view it feeds.
pub(crate) struct DeckHost {
    session: DeckSession<MemoryConn>,
    /// Methods the worker calls on the deck: `pkg.get` (PP-74).
    methods: Rc<MethodRouter<MemorySendStream>>,
    view: Option<WeakEntity<DeckView>>,
    /// The frame last handed to the view.
    shown: ShellFrame,
    kick: Option<mpsc::Sender<()>>,
}

impl DeckHost {
    /// A session over `rpc` that embeds the demo package (PP-22) and ingests
    /// the fixture workspace.
    ///
    /// # Errors
    ///
    /// The engine, the embedded package, or the fixture is invalid.
    pub(crate) fn new(rpc: RpcConn<MemoryConn>) -> Result<Self, Box<dyn Error>> {
        let worker = WorkerId::new(DEMO_WORKER).ok_or("demo worker id is bounded")?;
        // Asserted, not measured: the in-process pair has one direct path,
        // and nothing measures its RTT, so the chrome shows 0 ms.
        let link = LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 0,
        };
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
        let mut session = DeckSession::new(rpc, worker, DEMO_WORKER, link, viewers);
        session.ingest_workspace(&fixtures::workspace())?;
        Ok(Self {
            shown: session.frame(),
            session,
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

    /// Routes one input and pumps, so its queued intents start at once.
    pub(crate) fn input(
        &mut self,
        input: ShellInput,
        cx: &mut Context<Self>,
    ) -> (Delivery, ShellFrame) {
        // A refusal is recorded as the instance's notice inside the frame.
        let delivery = match self.session.input(input) {
            Ok(_) => Delivery::Accepted,
            Err(_) => Delivery::Refused,
        };
        self.session.pump();
        self.spawn_tasks(cx);
        self.kick();
        // The view shows this frame from the sink reply.
        self.shown = self.session.frame();
        (delivery, self.shown.clone())
    }

    /// Applies available sync frames and call outcomes; pushes a changed frame.
    fn step(&mut self, cx: &mut Context<Self>) {
        let changed = self.session.pump();
        self.spawn_tasks(cx);
        if changed {
            self.show(cx);
        }
    }

    /// Marks the worker link offline after the connection ended.
    fn offline(&mut self, code: &'static str, cx: &mut Context<Self>) {
        // The session worker is always known to its own model.
        drop(self.session.set_link(LinkState::Offline { code }));
        self.show(cx);
    }

    fn spawn_tasks(&mut self, cx: &mut Context<Self>) {
        for task in self.session.take_tasks() {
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
        let frame = self.session.frame();
        if frame == self.shown {
            return;
        }
        self.shown = frame.clone();
        if let Some(view) = self.view.as_ref().and_then(WeakEntity::upgrade) {
            view.update(cx, |view, cx| view.set_frame(frame, cx));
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

/// Moves `host` into an entity and starts its pump loop and link watch.
///
/// `watch` is a second handle on the session's connection.
pub(crate) fn start(host: DeckHost, watch: RpcConn<MemoryConn>, cx: &mut App) -> Entity<DeckHost> {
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
                pumped.update(cx, |host, _| pin!(host.session.ready()).poll(task))
            })
            .await;
            pumped.update(cx, DeckHost::step);
        }
    })
    .detach();
    let watched = host.clone();
    let methods = Rc::clone(&host.read(cx).methods);
    cx.spawn(async move |cx| {
        let code = loop {
            match watch.accept().await {
                Ok(Incoming::Call(call)) => {
                    let methods = Rc::clone(&methods);
                    cx.spawn(async move |_| {
                        // A failed dispatch resets that call only.
                        drop(methods.dispatch(call).await);
                    })
                    .detach();
                }
                // The deck serves no sync channel; dropping it ends it.
                Ok(Incoming::Channel(channel)) => drop(channel),
                Err(error) => break error.code(),
            }
        };
        watched.update(cx, |host, cx| host.offline(code, cx));
    })
    .detach();
    host
}

/// Builds the `DeckView` over `host` and registers it as the frame target.
pub(crate) fn deck_view(host: &Entity<DeckHost>, cx: &mut Context<DeckView>) -> DeckView {
    let weak = cx.weak_entity();
    let frame = host.update(cx, |host, _| {
        host.view = Some(weak);
        host.shown = host.session.frame();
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
