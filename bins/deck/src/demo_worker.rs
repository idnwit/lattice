//! Test-only demo worker: the real worker app runtime on its own thread,
//! served over an in-process memory pair or over a real `lattice-node`.
//!
//! The deck binary dials a real worker through `lattice-node`; this module
//! keeps the R4 in-process worker for binary tests only (R6.3).
//!
//! One OS thread owns a `WorkerRuntime` over a memory package cache. The
//! worker ships no package (PP-7): the deck offers its built-in demo package
//! through `pkg.inventory`, the worker pulls it through `pkg.get`, and
//! reconciliation starts the demo as its worker-mode singleton (IM-34) at
//! the ID-36 `iid`. The runtime outlives each connection, so a deck that
//! reconnects finds the same state.

use std::error::Error;
use std::future::Future;
use std::path::PathBuf;
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Instant;

use lattice_app_runtime::{
    FolderCheck, FolderProbe, PRJ_STORE_FILE, ProjectRoots, ProjectStore, StateSchema,
    WSPC_STORE_FILE, WorkerRuntime, WorkspaceStore, canonical_dir,
};
use lattice_demo_package::{APP_ID, SCHEMA_VERSION, demo_registry};
use lattice_link_contract::NodeId;
use lattice_node::NodeHandle;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_reliable_contract::{CloseReason, ReliableConn};
use lattice_reliable_memory::{MemoryConn, conn_pair};
use lattice_reliable_quic::QuicConn;
use lattice_rpc::{INTENT_CHANNEL_ID, Incoming, MethodRouter, RpcConn};
use lattice_sync_state::encode_node;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use tokio::sync::mpsc;

use crate::fixtures::{self, FIXTURE_PROJECT};

/// Accepted calls and channels waiting for the owner loop.
const INCOMING_QUEUE_LEN: usize = 16;

/// New connections waiting for the owner loop.
const CONNECTION_QUEUE_LEN: usize = 4;

/// Node id of the deck end of the in-process pair.
pub(crate) const DECK_NODE: [u8; 32] = [1; 32];

/// Node id of the worker end of the in-process pair.
pub(crate) const WORKER_NODE: [u8; 32] = [2; 32];

type Task = Pin<Box<dyn Future<Output = ()>>>;

/// Starts the demo worker on its own thread and returns the deck's end.
///
/// The worker closes the connection when it stops, fails, or panics, so the
/// deck sees the link go offline.
pub(crate) fn connect() -> Result<RpcConn<MemoryConn>, Box<dyn Error>> {
    spawn_worker(|rpc| {
        let (connections, source) = mpsc::channel(1);
        connections.try_send(rpc).ok();
        // One connection only: the source ends after it.
        drop(connections);
        let (_kill, kill) = mpsc::channel(1);
        serve(source, kill, NodeId::from_bytes(DECK_NODE), Vec::new());
    })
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

/// A demo worker serving every deck connection its node accepts.
///
/// Dropping it stops the worker thread, which then shuts its node down.
pub(crate) struct NodeWorker {
    kill: mpsc::Sender<()>,
}

impl NodeWorker {
    /// Closes the worker's current deck connection, as a crash of that
    /// connection would; the runtime and its state stay.
    pub(crate) fn kill_connection(&self) {
        self.kill.try_send(()).ok();
    }
}

/// Serves the demo over `node`'s inbound connections from `deck`.
pub(crate) fn serve_node(mut node: NodeHandle, deck: NodeId) -> Result<NodeWorker, Box<dyn Error>> {
    let mut incoming = node.incoming()?;
    let (kill_tx, kill) = mpsc::channel(1);
    thread::Builder::new()
        .name("demo-node-worker".to_owned())
        .spawn(move || {
            let (connections, source) = mpsc::channel::<RpcConn<QuicConn>>(CONNECTION_QUEUE_LEN);
            let forward: Task = Box::pin(async move {
                while let Some((_peer, conn)) = incoming.next().await {
                    if connections.send(conn.into_rpc()).await.is_err() {
                        return;
                    }
                }
            });
            serve(source, kill, deck, vec![forward]);
            // The node ends with the worker; a failed join is a test failure
            // elsewhere, so its result is not needed here.
            drop(node.shutdown());
        })?;
    Ok(NodeWorker { kill: kill_tx })
}

/// Writes the fixture `/workspace` and `/projects` stores a test worker
/// loads at start.
fn seeded_store_dir() -> Result<tempfile::TempDir, Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    std::fs::write(
        dir.path().join(WSPC_STORE_FILE),
        encode_node(&fixtures::workspace()),
    )?;
    let projects = format!(
        "[[projects]]\nid = \"{FIXTURE_PROJECT}\"\nname = \"Demo project\"\nfolder = \"/work/demo\"\ncreated = 1\n"
    );
    std::fs::write(dir.path().join(PRJ_STORE_FILE), projects)?;
    Ok(dir)
}

/// Closes the connection when the worker thread ends, unwinding included.
struct CloseOnDrop(RpcConn<MemoryConn>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close(CloseReason::Done);
    }
}

/// Runs the worker until its connection source and every connection end,
/// or the worker fails.
fn serve<C>(
    connections: mpsc::Receiver<RpcConn<C>>,
    kill: mpsc::Receiver<()>,
    deck: NodeId,
    tasks: Vec<Task>,
) where
    C: ReliableConn + Clone + Sync + 'static,
{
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
    match Worker::start(connections, kill, deck, tasks) {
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
struct Worker<C: ReliableConn> {
    runtime: WorkerRuntime<MemoryStore>,
    methods: Rc<MethodRouter<C::Send>>,
    /// New deck connections; `None` once the source ended.
    connections: Option<mpsc::Receiver<RpcConn<C>>>,
    incoming: mpsc::Receiver<Incoming<C::Send, C::Recv>>,
    /// Dropped with the connection source, so `incoming` ends with the last
    /// connection.
    incoming_tx: Option<mpsc::Sender<Incoming<C::Send, C::Recv>>>,
    kill: mpsc::Receiver<()>,
    /// The current deck connection: the worker's `pkg.get` pulls (PP-45).
    to_deck: Option<RpcConn<C>>,
    tasks: Vec<Task>,
    /// Keeps the seeded store directory alive for the runtime.
    _store_dir: tempfile::TempDir,
}

impl<C> Worker<C>
where
    C: ReliableConn + Clone + Sync + 'static,
{
    fn start(
        connections: mpsc::Receiver<RpcConn<C>>,
        kill: mpsc::Receiver<()>,
        deck: NodeId,
        tasks: Vec<Task>,
    ) -> Result<Self, Box<dyn Error>> {
        let engine = WasmEngine::new(EngineLimits::default())?;
        // The demo worker keeps no durable state across worker restarts,
        // but its one run serves real workspace and project stores seeded
        // with the demo fixture.
        let (cache, _discarded) = PackageCache::open(MemoryStore::new())?;
        let store_dir = seeded_store_dir()?;
        let (workspace_store, workspace_tree) = WorkspaceStore::load(store_dir.path())?;
        let project_store = ProjectStore::load(store_dir.path())?;
        let probe: FolderProbe =
            Arc::new(|folder| Box::pin(async move { canonical_dir(&folder) }) as FolderCheck);
        // Test-only roots: the host temp dir is the only project root, so
        // tests can create folders under it deterministically and root-safely.
        let temp_root = canonical_dir(&std::env::temp_dir())
            .ok_or("the host temp dir is a canonical directory")?;
        let mut runtime =
            WorkerRuntime::new_workspace_store(cache, engine, workspace_store, workspace_tree)?
                .with_projects(
                    project_store,
                    probe,
                    ProjectRoots::new(vec![PathBuf::from(temp_root)], Vec::new()),
                )?;
        runtime.register_schema(
            APP_ID,
            StateSchema {
                schema_version: SCHEMA_VERSION,
                registry: demo_registry,
            },
        );
        runtime.register_schema(
            lattice_files_package::APP_ID,
            StateSchema {
                schema_version: lattice_files_package::SCHEMA_VERSION,
                registry: lattice_files_package::files_registry,
            },
        );
        runtime.register_schema(
            lattice_stats_package::APP_ID,
            StateSchema {
                schema_version: lattice_stats_package::SCHEMA_VERSION,
                registry: lattice_stats_package::stats_registry,
            },
        );
        let mut methods = MethodRouter::new();
        runtime.register(&mut methods, deck);
        let (incoming_tx, incoming) = mpsc::channel(INCOMING_QUEUE_LEN);
        Ok(Self {
            runtime,
            methods: Rc::new(methods),
            connections: Some(connections),
            incoming,
            incoming_tx: Some(incoming_tx),
            kill,
            to_deck: None,
            tasks,
            _store_dir: store_dir,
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
            let attached = self.attach(&mut cx);
            match self.kill.poll_recv(&mut cx) {
                Poll::Ready(Some(())) => {
                    if let Some(conn) = self.to_deck.take() {
                        conn.close(CloseReason::Done);
                    }
                }
                // The test dropped its handle: the worker stops.
                Poll::Ready(None) => return Ok(()),
                Poll::Pending => {}
            }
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
            if let Some(fetch) = pump.packages.fetch
                && let Some(to_deck) = &self.to_deck
            {
                let conn = RpcConn::new(to_deck.conn().clone());
                self.tasks
                    .push(Box::pin(self.runtime.fetch_task(conn, fetch)));
            }
            let mut ready = pin!(self.runtime.ready());
            let is_ready = ready.as_mut().poll(&mut cx).is_ready();
            if !is_ready && accepted == 0 && attached == 0 && !fetching {
                thread::park();
            }
        }
    }

    /// Serves each new deck connection; returns how many arrived.
    fn attach(&mut self, cx: &mut Context<'_>) -> usize {
        let mut attached = 0;
        while let Some(source) = &mut self.connections {
            let rpc = match source.poll_recv(cx) {
                Poll::Ready(Some(rpc)) => rpc,
                Poll::Ready(None) => {
                    self.connections = None;
                    self.incoming_tx = None;
                    break;
                }
                Poll::Pending => break,
            };
            if let Some(sink) = self.incoming_tx.clone() {
                let accepting = RpcConn::new(rpc.conn().clone());
                self.tasks.push(Box::pin(async move {
                    // The loop ends when the connection closes.
                    while let Ok(next) = accepting.accept().await {
                        if sink.send(next).await.is_err() {
                            return;
                        }
                    }
                }));
            }
            self.to_deck = Some(rpc);
            attached += 1;
        }
        attached
    }

    /// Turns accepted calls and channels into driver futures; `None` once
    /// the connection source and every connection ended.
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
                Poll::Ready(Some(Incoming::Channel(channel)))
                    if channel.channel_id() == INTENT_CHANNEL_ID =>
                {
                    let served = self.runtime.accept_intents(channel);
                    self.tasks.push(Box::pin(async move {
                        // The deck observes the channel end.
                        drop(served.await);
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
