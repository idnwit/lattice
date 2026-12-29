//! Shared deterministic harness: a real `DeckSession` against a
//! `WorkerRuntime` over one `lattice-reliable-memory` pair. One thread polls
//! every future round-robin with a no-op waker and pumps both owners
//! between rounds. Every wait is bounded.
#![allow(
    dead_code,
    reason = "each integration test binary uses a different subset"
)]

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};

use bytes::Bytes;
use lattice_app_host::{InstancePhase, ProjectId, scoped_iid};
use lattice_app_package::{InstanceMode, Manifest, Package};
use lattice_app_runtime::{StateSchema, WorkerRuntime};
use lattice_app_service::Entropy;
use lattice_deck_model::{
    DeckModel, DeckModelError, LinkPath, LinkState, PlacementContent, ShellFrame, ShellInput,
    ShellSurface, ViewerInput, WorkerConfig, WorkerId,
};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, DeckSession, SendViewerFactory, ViewerPackages,
};
use lattice_demo_package::demo_registry;
use lattice_input_events::InputEvent;
use lattice_link_contract::NodeId;
use lattice_package_cache::{PackageCache, PackageStore};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{INTENT_CHANNEL_ID, Incoming, MethodRouter, RpcConn};
use lattice_sync_state::{Node, ObjectNode, Registry};
use lattice_view_tree::Widget;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{
    INSTANCES_STREAM, InstanceCloseRequest, InstanceCloseResponse, InstanceCreateRequest,
    InstanceCreateResponse, InstanceId, METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE,
    decode_canonical, encode_canonical,
};
use tokio::sync::{mpsc, oneshot};

pub(crate) const MAX_STEPS: usize = 40_000;

/// The fixture project R5 seeds in the worker project set (ROADMAP R5).
pub(crate) const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

pub(crate) type Task = Pin<Box<dyn Future<Output = ()>>>;
type Accepted = Incoming<MemorySendStream, MemoryRecvStream>;

pub(crate) const DECK_NODE: [u8; 32] = [1; 32];

/// Polls every task once; finished tasks are dropped.
pub(crate) fn poll_tasks(tasks: &mut Vec<Task>) {
    let mut cx = Context::from_waker(Waker::noop());
    tasks.retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
}

/// The demo's worker singleton `iid` (ID-36).
pub(crate) fn demo_iid() -> InstanceId {
    scoped_iid(InstanceMode::Worker, lattice_demo_package::APP_ID, None)
}

/// The deck's viewer sources: `embedded` built-in packages, the real
/// engine, the demo and sample schemas, and no fetch deadline.
pub(crate) fn viewers(embedded: &[Package]) -> ViewerPackages {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let compile: CompileViewer = Arc::new(
        move |module: &[u8], _manifest: &Manifest, _built_in: bool| {
            let viewer = engine.compile_viewer(module).ok()?;
            Some(Arc::new(viewer) as SendViewerFactory)
        },
    );
    let timer = Box::new(|_| Box::pin(std::future::pending()) as _);
    let mut viewers = ViewerPackages::new(compile, timer, DeckPackages::new(embedded));
    viewers.register_schema(
        lattice_demo_package::APP_ID,
        AppSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: demo_registry,
        },
    );
    viewers.register_schema(
        lattice_sample_package::APP_ID,
        AppSchema {
            schema_version: lattice_sample_package::SCHEMA_VERSION,
            registry: Registry::new,
        },
    );
    viewers.register_schema(
        lattice_echo_package::APP_ID,
        AppSchema {
            schema_version: lattice_echo_package::SCHEMA_VERSION,
            registry: lattice_echo_package::echo_registry,
        },
    );
    viewers
}

/// The committed demo and sample packages, as a deck embeds them (PP-22).
pub(crate) fn built_in() -> Vec<Package> {
    [
        lattice_demo_package::PACKAGE_BYTES,
        lattice_sample_package::PACKAGE_BYTES,
    ]
    .iter()
    .map(|bytes| Package::decode(bytes).expect("committed package"))
    .collect()
}

/// A worker runtime over `cache` with the demo schema (DEMO-20) and the
/// fixture project.
pub(crate) fn runtime<S: PackageStore>(cache: PackageCache<S>) -> WorkerRuntime<S> {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    configured(WorkerRuntime::new(cache, engine).expect("runtime"))
}

/// Like [`runtime`], drawing reconcile incarnations from `entropy`.
pub(crate) fn runtime_with_entropy<S: PackageStore>(
    cache: PackageCache<S>,
    entropy: Entropy,
) -> WorkerRuntime<S> {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    configured(WorkerRuntime::with_entropy(cache, engine, entropy).expect("runtime"))
}

fn configured<S: PackageStore>(mut runtime: WorkerRuntime<S>) -> WorkerRuntime<S> {
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: demo_registry,
        },
    );
    runtime.set_projects(BTreeSet::from([ProjectId::new(PROJECT).expect("project")]));
    runtime
}

fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// Fixture `/workspace`: one tab placing `iids` in order (ROADMAP R4).
pub(crate) fn workspace(iids: &[&InstanceId]) -> Node {
    let placements = iids
        .iter()
        .enumerate()
        .map(|(index, iid)| {
            object(
                "placement",
                &[
                    ("id", Node::string(&format!("placement-{index}"))),
                    ("instance", Node::string(iid.as_str())),
                    ("surface", Node::string("main")),
                ],
            )
        })
        .collect();
    let tab = object(
        "tab",
        &[
            ("id", Node::string("tab-1")),
            ("title", Node::string("Runtime")),
            ("placements", Node::List(placements)),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("project", Node::string(PROJECT)),
            ("title", Node::string("Runtime session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

/// A press on `key` of `iid`'s main surface.
pub(crate) fn press(iid: &InstanceId, key: &str) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        iid.clone(),
        ShellSurface::Main,
        key,
        InputEvent::Press,
    ))
}

/// One side's accept loop, feeding a bounded queue.
fn accept_loop(rpc: RpcConn<MemoryConn>) -> (Task, mpsc::Receiver<Accepted>) {
    let (incoming_tx, incoming) = mpsc::channel(16);
    let task: Task = Box::pin(async move {
        while let Ok(next) = rpc.accept().await {
            if incoming_tx.send(next).await.is_err() {
                return;
            }
        }
    });
    (task, incoming)
}

/// The worker side: the runtime, its router, and its driver futures.
pub(crate) struct Worker<S> {
    pub(crate) runtime: WorkerRuntime<S>,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Accepted>,
    to_deck: RpcConn<MemoryConn>,
    tasks: Vec<Task>,
    /// Sync channel drivers still running.
    pub(crate) drivers: Vec<Task>,
    /// `pkg.get` fetches the worker started (PP-13, PP-45).
    pub(crate) fetches: usize,
}

impl<S: PackageStore + 'static> Worker<S> {
    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        poll_tasks(&mut self.drivers);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    let methods = Rc::clone(&self.methods);
                    self.tasks.push(Box::pin(async move {
                        // A failed dispatch resets that call only.
                        drop(methods.dispatch(call).await);
                    }));
                }
                Incoming::Channel(channel) if channel.channel_id() == INTENT_CHANNEL_ID => {
                    let served = self.runtime.accept_intents(channel);
                    self.drivers.push(Box::pin(async move {
                        drop(served.await);
                    }));
                }
                Incoming::Channel(channel) => {
                    let driver = self.runtime.accept_sync(channel).expect("sync channel");
                    self.drivers.push(Box::pin(async move {
                        drop(driver.serve().await);
                    }));
                }
            }
        }
        let pump = self.runtime.pump(Instant::now()).expect("runtime pump");
        if let Some(fetch) = pump.packages.fetch {
            self.fetches += 1;
            let conn = RpcConn::new(self.to_deck.conn().clone());
            self.tasks
                .push(Box::pin(self.runtime.fetch_task(conn, fetch)));
        }
    }

    /// The committed phase of `iid` in `/instances`, when present.
    pub(crate) fn phase(&self, iid: &InstanceId) -> Option<InstancePhase> {
        let Some(Node::Map(records)) = self.runtime.host().owner().state(INSTANCES_STREAM) else {
            return None;
        };
        records.get(iid.as_str())?;
        self.runtime
            .host()
            .instance_status(iid.as_str())
            .map(|status| status.phase)
    }

    /// Whether `/instances` holds a record for `iid`.
    pub(crate) fn has_record(&self, iid: &InstanceId) -> bool {
        matches!(
            self.runtime.host().owner().state(INSTANCES_STREAM),
            Some(Node::Map(records)) if records.contains_key(iid.as_str())
        )
    }
}

/// The deck side of one connection: the session plus the deck-wide model
/// and viewer sources it borrows, owned here exactly like the host owns
/// them.
pub(crate) struct DeckWorld {
    session: DeckSession<MemoryConn>,
    model: DeckModel,
    viewers: ViewerPackages,
}

impl DeckWorld {
    /// Routes one input through the borrowed model.
    pub(crate) fn input(
        &mut self,
        input: ShellInput,
    ) -> Result<lattice_deck_session::InputOutcome, lattice_deck_session::SessionInputError> {
        self.session.input(&mut self.model, input)
    }

    /// Pumps the session against the borrowed model and viewer sources.
    pub(crate) fn pump(&mut self) -> bool {
        self.session.pump(&mut self.model, &mut self.viewers)
    }

    /// Driver futures produced since the last call.
    pub(crate) fn take_tasks(&mut self) -> Vec<Task> {
        self.session
            .take_tasks()
            .into_iter()
            .map(|task| -> Task { task })
            .collect()
    }

    /// Whether an instance currently has a viewer attachment.
    pub(crate) fn is_attached(&self, iid: &InstanceId) -> bool {
        self.session.is_attached(iid)
    }

    /// Ingests one manual `/workspace` snapshot.
    pub(crate) fn ingest_workspace(&mut self, root: &Node) -> Result<(), DeckModelError> {
        self.session.ingest_workspace(&mut self.model, root)
    }

    /// The current shell frame of the owned model.
    pub(crate) fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }
}

/// A deck session and a worker runtime on one in-process connection.
pub(crate) struct World<S> {
    pub(crate) deck: DeckWorld,
    deck_rpc: RpcConn<MemoryConn>,
    deck_methods: Rc<MethodRouter<MemorySendStream>>,
    deck_incoming: mpsc::Receiver<Accepted>,
    pub(crate) deck_tasks: Vec<Task>,
    pub(crate) worker: Worker<S>,
}

impl<S: PackageStore + 'static> World<S> {
    /// Connects a deck embedding `embedded` to `runtime`; the deck offers
    /// its inventory at once (PP-12).
    pub(crate) fn connect(runtime: WorkerRuntime<S>, embedded: &[Package]) -> Self {
        let (deck_rpc, worker_rpc) =
            conn_pair(NodeId::from_bytes(DECK_NODE), NodeId::from_bytes([2; 32])).expect("pair");
        let (deck_rpc, worker_rpc) = (RpcConn::new(deck_rpc), RpcConn::new(worker_rpc));
        let mut deck_methods = MethodRouter::new();
        DeckPackages::new(embedded).register(&mut deck_methods);
        let (deck_accept, deck_incoming) = accept_loop(RpcConn::new(deck_rpc.conn().clone()));
        let mut worker_methods = MethodRouter::new();
        runtime.register(&mut worker_methods, NodeId::from_bytes(DECK_NODE));
        let to_deck = RpcConn::new(worker_rpc.conn().clone());
        let (worker_accept, incoming) = accept_loop(worker_rpc);
        let probe = RpcConn::new(deck_rpc.conn().clone());
        let worker = WorkerId::new("worker-a").expect("worker id");
        let link = LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        };
        let viewers = viewers(embedded);
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(worker.clone(), "build-01", link));
        let session = DeckSession::new(deck_rpc, worker, &viewers);
        let deck = DeckWorld {
            session,
            model,
            viewers,
        };
        Self {
            deck,
            deck_rpc: probe,
            deck_methods: Rc::new(deck_methods),
            deck_incoming,
            deck_tasks: vec![deck_accept],
            worker: Worker {
                runtime,
                methods: Rc::new(worker_methods),
                incoming,
                to_deck,
                tasks: vec![worker_accept],
                drivers: Vec::new(),
                fetches: 0,
            },
        }
    }

    pub(crate) fn step(&mut self) {
        self.worker.step();
        while let Ok(next) = self.deck_incoming.try_recv() {
            // The worker opens calls only: its `pkg.get` pulls (PP-45).
            if let Incoming::Call(call) = next {
                let methods = Rc::clone(&self.deck_methods);
                self.deck_tasks.push(Box::pin(async move {
                    drop(methods.dispatch(call).await);
                }));
            }
        }
        for task in self.deck.take_tasks() {
            self.deck_tasks.push(task);
        }
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
    }

    /// Steps until `done`, at most `MAX_STEPS` rounds.
    pub(crate) fn until(&mut self, case: &str, mut done: impl FnMut(&Self) -> bool) {
        for _ in 0..MAX_STEPS {
            self.step();
            if done(self) {
                return;
            }
            thread::sleep(Duration::from_micros(50));
        }
        panic!("case={case} timed out");
    }

    /// Steps until `count` packages are cached. The pump that installs a
    /// package also reconciles it, so its app is then known to the host
    /// and `instance.create` cannot race provisioning (IR: `unknown_app`).
    pub(crate) fn until_provisioned(&mut self, count: usize) {
        self.until("provisioned", |world| {
            world.worker.runtime.packages().cache().len() == count
        });
    }

    /// Steps a fixed number of rounds so in-flight work lands.
    pub(crate) fn settle(&mut self) {
        for _ in 0..200 {
            self.step();
        }
    }

    /// One unary call from the deck, stepped to its answer; `None` when
    /// the call reset.
    pub(crate) fn call(&mut self, method: &str, payload: Vec<u8>) -> Option<Bytes> {
        let (tx, mut rx) = oneshot::channel();
        let rpc = RpcConn::new(self.deck_rpc.conn().clone());
        let method = method.to_owned();
        self.deck_tasks.push(Box::pin(async move {
            drop(tx.send(rpc.unary_call_bytes(&method, &payload).await.ok()));
        }));
        let mut answer = None;
        self.until("call", |_| false_then_poll(&mut rx, &mut answer));
        answer.flatten()
    }

    /// A fresh RPC handle on the deck side of the connection.
    pub(crate) fn deck_rpc(&self) -> RpcConn<MemoryConn> {
        RpcConn::new(self.deck_rpc.conn().clone())
    }

    /// `instance.create` of `app` in the fixture project.
    pub(crate) fn create(&mut self, app: &str) -> InstanceCreateResponse {
        self.create_in(app, PROJECT)
    }

    /// `instance.create` of `app` in `project`.
    pub(crate) fn create_in(&mut self, app: &str, project: &str) -> InstanceCreateResponse {
        let request = InstanceCreateRequest {
            app: app.to_owned(),
            project: project.to_owned(),
        };
        let bytes = self
            .call(METHOD_INSTANCE_CREATE, encode_canonical(&request))
            .expect("instance.create answers");
        decode_canonical(&bytes).expect("canonical create response")
    }

    /// `instance.create` of `app` that must succeed; returns the new iid.
    pub(crate) fn create_ok(&mut self, app: &str) -> InstanceId {
        match self.create(app) {
            InstanceCreateResponse::Ok(iid) => InstanceId::new(&iid).expect("ID-25 iid"),
            InstanceCreateResponse::Error(error) => panic!("create refused: {error:?}"),
        }
    }

    /// `instance.close` of `iid`.
    pub(crate) fn close(&mut self, iid: &InstanceId) -> InstanceCloseResponse {
        let request = InstanceCloseRequest {
            iid: iid.as_str().to_owned(),
        };
        let bytes = self
            .call(METHOD_INSTANCE_CLOSE, encode_canonical(&request))
            .expect("instance.close answers");
        decode_canonical(&bytes).expect("canonical close response")
    }

    /// One raw intent call, as a deck viewer sends it.
    pub(crate) fn intent(&mut self, app: &str, iid: &InstanceId, action: &str) -> Option<Bytes> {
        self.call(&format!("app.{app}.{}.{action}", iid.as_str()), Vec::new())
    }

    /// Content of the placement at `index` of the fixture tab.
    pub(crate) fn content(&self, index: usize) -> PlacementContent {
        self.deck.frame().workspace().sessions()[0].tabs()[0].placements()[index]
            .content()
            .clone()
    }

    /// Text of the node `key` in the ready placement at `index`.
    pub(crate) fn text(&self, index: usize, key: &str) -> Option<String> {
        let PlacementContent::Ready { nodes, .. } = self.content(index) else {
            return None;
        };
        nodes
            .into_iter()
            .find(|node| node.key == key)
            .and_then(|node| match node.widget {
                Widget::Text { text, .. } => Some(text),
                _ => None,
            })
    }

    /// Ends the connection as a worker shutdown does and returns the
    /// runtime's cache.
    pub(crate) fn shutdown(self) -> PackageCache<S> {
        self.worker.runtime.into_cache()
    }
}

/// Moves a ready answer out of `rx`; the step predicate is its presence.
fn false_then_poll<T>(rx: &mut oneshot::Receiver<T>, answer: &mut Option<T>) -> bool {
    if let Ok(value) = rx.try_recv() {
        *answer = Some(value);
    }
    answer.is_some()
}
