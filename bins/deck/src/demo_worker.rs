//! Temporary demo host: an in-process worker serving the WASM demo app.
//!
//! This is the boundary of R4 exit criterion 5. The deck sees only
//! [`connect`], which returns one RPC connection end. R5 moves the demo onto
//! the real app runtime and allocates instance ids (ID-25); R6 replaces
//! [`connect`] with a real node connection to a paired worker.
//!
//! Behind the boundary, one OS thread owns an `AppService` with the demo
//! package and serves it over a `lattice-reliable-memory` pair. The demo runs
//! as a worker singleton with the constant [`DEMO_IID`] and incarnation 1.

use std::error::Error;
use std::future::Future;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use lattice_app_host::{AppHost, AppPackage};
use lattice_app_service::AppService;
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_link_contract::NodeId;
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::InstanceId;
use tokio::sync::mpsc;

/// Instance id of the demo worker singleton (temporary; R5 uses ID-25).
pub(crate) const DEMO_IID: &str = "de300000000000000000000000000001";

/// Incarnation of the demo instance: the host starts it once.
const DEMO_INCARNATION: u64 = 1;

/// Accepted calls and channels waiting for the owner loop.
const INCOMING_QUEUE_LEN: usize = 16;

/// Node id of the deck end of the in-process pair.
const DECK_NODE: [u8; 32] = [1; 32];

/// Node id of the worker end of the in-process pair.
const WORKER_NODE: [u8; 32] = [2; 32];

type Task = Pin<Box<dyn Future<Output = ()>>>;
type Accepted = Incoming<MemorySendStream, MemoryRecvStream>;

/// Starts the demo worker on its own thread and returns the deck's end.
///
/// The worker closes the connection when it stops, fails, or panics, so the
/// deck sees the link go offline.
///
/// # Errors
///
/// The memory pair or the worker thread could not be created.
pub(crate) fn connect() -> Result<RpcConn<MemoryConn>, Box<dyn Error>> {
    spawn_worker(serve)
}

/// Runs `body` on the worker thread over the worker end of a fresh pair.
///
/// The connection closes when `body` returns or unwinds.
pub(crate) fn spawn_worker(
    body: impl FnOnce(RpcConn<MemoryConn>) + Send + 'static,
) -> Result<RpcConn<MemoryConn>, Box<dyn Error>> {
    let (deck, worker) = conn_pair(
        NodeId::from_bytes(DECK_NODE),
        NodeId::from_bytes(WORKER_NODE),
    )?;
    thread::Builder::new()
        .name("demo-worker".to_owned())
        .spawn(move || {
            let _closes = CloseOnDrop(RpcConn::new(worker.clone()));
            body(RpcConn::new(worker));
        })?;
    Ok(RpcConn::new(deck))
}

/// Closes the connection when the worker thread ends, unwinding included.
struct CloseOnDrop(RpcConn<MemoryConn>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close(CloseReason::Done);
    }
}

/// The demo instance id.
#[expect(
    clippy::expect_used,
    reason = "DEMO_IID is a compile-time 32-character lowercase hexadecimal constant, so ID-25 validation is total"
)]
pub(crate) fn demo_iid() -> InstanceId {
    InstanceId::new(DEMO_IID).expect("DEMO_IID is 32 lowercase hexadecimal characters")
}

/// Runs the worker until the connection ends or the worker fails.
fn serve(rpc: RpcConn<MemoryConn>) {
    match Worker::start(rpc) {
        Ok(worker) => {
            if let Err(error) = worker.run() {
                eprintln!("lattice-deck: demo worker stopped: {error}");
            }
        }
        Err(error) => eprintln!("lattice-deck: demo worker failed to start: {error}"),
    }
}

/// Wakes the worker thread when any of its futures can progress.
struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// The single owner of the app service and its driver futures.
struct Worker {
    service: AppService,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Accepted>,
    tasks: Vec<Task>,
}

impl Worker {
    fn start(rpc: RpcConn<MemoryConn>) -> Result<Self, Box<dyn Error>> {
        let engine = WasmEngine::new(EngineLimits::default())?;
        let runner = engine.compile_runner(RUNNER_COMPONENT)?;
        let mut host = AppHost::new()?;
        host.register_package(AppPackage {
            app_id: APP_ID.to_owned(),
            package_id: CANONICAL_PACKAGE_ID.to_owned(),
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
            runner_factory: Arc::new(runner),
        })?;
        host.start_instance(APP_ID, demo_iid(), DEMO_INCARNATION)?;
        let service = AppService::new(host);
        let mut methods = MethodRouter::new();
        service.register(&mut methods);
        let (incoming_tx, incoming) = mpsc::channel(INCOMING_QUEUE_LEN);
        let accept: Task = Box::pin(async move {
            // The loop ends when the connection closes; dropping the sender
            // then ends the owner loop.
            while let Ok(next) = rpc.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Ok(Self {
            service,
            methods: Rc::new(methods),
            incoming,
            tasks: vec![accept],
        })
    }

    /// Polls every future with a waker that unparks this thread, and parks
    /// only when nothing progressed.
    fn run(mut self) -> Result<(), Box<dyn Error>> {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut cx = Context::from_waker(&waker);
        loop {
            self.tasks
                .retain_mut(|task| task.as_mut().poll(&mut cx).is_pending());
            let accepted = match self.accept(&mut cx) {
                Some(accepted) => accepted,
                None => return Ok(()),
            };
            self.service.pump()?;
            let ready = pin!(self.service.ready()).poll(&mut cx).is_ready();
            if !ready && accepted == 0 {
                thread::park();
            }
        }
    }

    /// Turns accepted calls and channels into driver futures; `None` once
    /// the connection is gone.
    fn accept(&mut self, cx: &mut Context<'_>) -> Option<usize> {
        let mut accepted = 0;
        loop {
            match self.incoming.poll_recv(cx) {
                Poll::Ready(Some(Incoming::Call(call))) => {
                    let methods = Rc::clone(&self.methods);
                    self.tasks.push(Box::pin(async move {
                        // A failed dispatch resets that call only.
                        drop(methods.dispatch(call).await);
                    }));
                }
                Poll::Ready(Some(Incoming::Channel(channel))) => {
                    match self.service.accept_sync(channel) {
                        Ok(driver) => self.tasks.push(Box::pin(async move {
                            // The channel end is observed by the owner router.
                            drop(driver.serve().await);
                        })),
                        Err(error) => eprintln!("lattice-deck: sync channel refused: {error}"),
                    }
                }
                Poll::Ready(None) => return None,
                Poll::Pending => return Some(accepted),
            }
            accepted += 1;
        }
    }
}
