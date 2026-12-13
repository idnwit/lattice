//! Temporary demo host: an in-process worker running the real worker app
//! runtime.
//!
//! This is the boundary of R4 exit criterion 5. The deck sees only
//! [`connect`], which returns one RPC connection end. R6 replaces
//! [`connect`] with a real node connection to a paired worker.
//!
//! Behind the boundary, one OS thread owns a `WorkerRuntime` over a memory
//! package cache and serves it over a `lattice-reliable-memory` pair. The
//! worker ships no package (PP-7): the deck offers its built-in demo package
//! through `pkg.inventory`, the worker pulls it through `pkg.get`, and
//! reconciliation starts the demo as its worker-mode singleton (IM-34) at
//! the ID-36 `iid`. The demo stops only with the worker (IM-26).

use std::error::Error;
use std::future::Future;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Instant;

use lattice_app_host::scoped_iid;
use lattice_app_package::InstanceMode;
use lattice_app_runtime::{StateSchema, WorkerRuntime};
use lattice_demo_package::{APP_ID, SCHEMA_VERSION, demo_registry};
use lattice_link_contract::NodeId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::InstanceId;
use tokio::sync::mpsc;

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

/// The demo's worker-mode singleton `iid` (ID-36).
pub(crate) fn demo_iid() -> InstanceId {
    scoped_iid(InstanceMode::Worker, APP_ID, None)
}

/// Runs the worker until the connection ends or the worker fails.
fn serve(rpc: RpcConn<MemoryConn>) {
    // Drives the fetch-deadline timer of `WorkerRuntime::ready` (PKR-17) on
    // its own thread; the owner loop only enters its context.
    let timer = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("demo-worker-timer")
        .enable_time()
        .build();
    let timer = match timer {
        Ok(timer) => timer,
        Err(error) => {
            eprintln!("lattice-deck: demo worker timer failed to start: {error}");
            return;
        }
    };
    let _context = timer.enter();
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

/// The single owner of the worker runtime and its driver futures.
struct Worker {
    runtime: WorkerRuntime<MemoryStore>,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Accepted>,
    /// The worker's calls toward the deck: its `pkg.get` pulls (PP-45).
    to_deck: RpcConn<MemoryConn>,
    tasks: Vec<Task>,
}

impl Worker {
    fn start(rpc: RpcConn<MemoryConn>) -> Result<Self, Box<dyn Error>> {
        let engine = WasmEngine::new(EngineLimits::default())?;
        // The in-process worker keeps no durable state: R6 gives the real
        // worker its durable cache directory (PP-8).
        let (cache, _discarded) = PackageCache::open(MemoryStore::new())?;
        let mut runtime = WorkerRuntime::new(cache, engine)?;
        runtime.register_schema(
            APP_ID,
            StateSchema {
                schema_version: SCHEMA_VERSION,
                registry: demo_registry,
            },
        );
        let mut methods = MethodRouter::new();
        runtime.register(&mut methods, NodeId::from_bytes(DECK_NODE));
        let (incoming_tx, incoming) = mpsc::channel(INCOMING_QUEUE_LEN);
        let to_deck = RpcConn::new(rpc.conn().clone());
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
            runtime,
            methods: Rc::new(methods),
            incoming,
            to_deck,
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
            let Some(accepted) = self.accept(&mut cx) else {
                return Ok(());
            };
            let pump = self.runtime.pump(Instant::now())?;
            for (action, outcome) in &pump.reconciled {
                if let Err(error) = outcome {
                    eprintln!("lattice-deck: demo worker could not apply {action:?}: {error}");
                }
            }
            let fetching = pump.packages.fetch.is_some();
            if let Some(fetch) = pump.packages.fetch {
                let conn = RpcConn::new(self.to_deck.conn().clone());
                self.tasks
                    .push(Box::pin(self.runtime.fetch_task(conn, fetch)));
            }
            let ready = pin!(self.runtime.ready()).poll(&mut cx).is_ready();
            if !ready && accepted == 0 && !fetching {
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
                    match self.runtime.accept_sync(channel) {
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
