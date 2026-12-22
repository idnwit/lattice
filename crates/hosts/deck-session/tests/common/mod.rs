//! Shared deterministic harness: one thread polls every future round-robin
//! with a no-op waker; the deck session and the worker side are pumped
//! between rounds. Every wait is bounded.
#![allow(
    dead_code,
    reason = "each integration test binary uses a different subset"
)]

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use lattice_app_package::{Manifest, Package, PackageId, SettingsSnapshot};
use lattice_deck_bridge::{EffectDispatcher, HostedViewerFactory, UnavailableEffects};
use lattice_deck_model::{
    DeckModel, LinkPath, LinkState, PlacementContent, ShellFrame, ShellInput, ShellSurface,
    ViewerInput, WorkerConfig, WorkerId,
};
use lattice_deck_session::{
    AppSchema, CompileViewer, DeckPackages, DeckSession, FetchTimer, SendViewerFactory,
    ViewerPackages,
};
use lattice_demo_common::{KEY_COUNT, KEY_NOTE};
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, SCHEMA_VERSION, demo_registry,
};
use lattice_input_events::InputEvent;
use lattice_link_contract::NodeId;
use lattice_reliable_memory::{MemoryConn, conn_pair};
use lattice_rpc::RpcConn;
use lattice_sync_state::{Node, ObjectNode};
use lattice_view_tree::Widget;
use lattice_wasm_engine::{EngineLimits, ViewerGrants, WasmEngine};
use lattice_workspace::InstanceId;

pub(crate) const IID: &str = "0123456789abcdef0123456789abcdef";
pub(crate) const MAX_STEPS: usize = 20_000;
/// The project every fixture session belongs to (WSPC-36).
pub(crate) const FIXTURE_PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";

pub(crate) type Task = Pin<Box<dyn Future<Output = ()>>>;

pub(crate) fn iid() -> InstanceId {
    InstanceId::new(IID).expect("valid iid")
}

/// Polls every task once; finished tasks are dropped.
pub(crate) fn poll_tasks(tasks: &mut Vec<Task>) {
    let mut cx = Context::from_waker(Waker::noop());
    tasks.retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
}

/// Runs `step` until it returns true, at most `MAX_STEPS` rounds.
pub(crate) fn run_until(case: &str, mut step: impl FnMut() -> bool) {
    for _ in 0..MAX_STEPS {
        if step() {
            return;
        }
        thread::sleep(Duration::from_micros(100));
    }
    panic!("case={case} timed out");
}

pub(crate) fn memory_pair() -> (RpcConn<MemoryConn>, RpcConn<MemoryConn>) {
    let (deck, worker) =
        conn_pair(NodeId::from_bytes([1; 32]), NodeId::from_bytes([2; 32])).expect("pair");
    (RpcConn::new(deck), RpcConn::new(worker))
}

/// The demo app's state schema (DEMO-13).
pub(crate) const DEMO_SCHEMA: AppSchema = AppSchema {
    schema_version: SCHEMA_VERSION,
    registry: demo_registry,
};

/// The real demo package from its committed canonical bytes.
pub(crate) fn demo_package() -> Package {
    Package::decode(PACKAGE_BYTES).expect("committed demo package")
}

/// Package identifier a fixture record names for `app`: the real demo
/// package for the demo app, a stand-in hash for test-only apps.
pub(crate) fn package_of(app: &str) -> PackageId {
    if app == APP_ID {
        PackageId::parse(CANONICAL_PACKAGE_ID).expect("committed id")
    } else {
        PackageId::of_bytes(app.as_bytes())
    }
}

/// A fetch timer that never fires.
pub(crate) fn no_deadline() -> FetchTimer {
    Box::new(|_| Box::pin(std::future::pending()))
}

/// A compiler over the real engine.
pub(crate) fn engine_compile() -> CompileViewer {
    engine_compile_with(Arc::new(UnavailableEffects))
}

/// [`engine_compile`] with viewers whose effects go to `effects`.
pub(crate) fn engine_compile_with(effects: Arc<dyn EffectDispatcher>) -> CompileViewer {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    Arc::new(
        move |module: &[u8], manifest: &Manifest, built_in_trusted: bool| {
            let api = manifest.api_version();
            if manifest.uses_v1_2_layout() {
                let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
                    .ok()?
                    .encode();
                let grants = ViewerGrants::from_manifest(
                    api.major,
                    api.minor,
                    manifest.settings().len(),
                    manifest.queries().len(),
                    built_in_trusted,
                );
                let viewer = engine.compile_viewer_v1_2(module, grants).ok()?;
                let factory =
                    HostedViewerFactory::new_v1_2(viewer, snapshot, Arc::clone(&effects)).ok()?;
                return Some(Arc::new(factory) as SendViewerFactory);
            }
            if manifest.uses_v1_1_layout() {
                let snapshot = SettingsSnapshot::from_defaults(manifest.settings())
                    .ok()?
                    .encode();
                let grants = ViewerGrants::from_manifest(
                    api.major,
                    api.minor,
                    manifest.settings().len(),
                    manifest.queries().len(),
                    built_in_trusted,
                );
                let viewer = engine.compile_viewer_v1_1(module, grants).ok()?;
                let factory =
                    HostedViewerFactory::new(viewer, snapshot, Arc::clone(&effects)).ok()?;
                return Some(Arc::new(factory) as SendViewerFactory);
            }
            let viewer = engine.compile_viewer(module).ok()?;
            Some(Arc::new(viewer) as SendViewerFactory)
        },
    )
}

/// Viewer sources over `embedded` that compile with `compile` and fetch
/// through `timer`.
pub(crate) fn sources(
    compile: CompileViewer,
    timer: FetchTimer,
    embedded: &[Package],
) -> ViewerPackages {
    ViewerPackages::new(compile, timer, DeckPackages::new(embedded))
}

/// Viewer sources without embedded packages that compile with the real
/// engine and fetch through `timer`.
pub(crate) fn viewer_packages(timer: FetchTimer) -> ViewerPackages {
    sources(engine_compile(), timer, &[])
}

/// The deck-side world of one worker connection: the session plus the
/// deck-wide model and viewer sources it borrows, owned here exactly like
/// the host owns them.
pub(crate) struct Deck {
    pub(crate) session: DeckSession<MemoryConn>,
    pub(crate) model: DeckModel,
    pub(crate) viewers: ViewerPackages,
}

impl Deck {
    /// The worker id of every fixture deck.
    pub(crate) fn worker() -> WorkerId {
        WorkerId::new("worker-a").expect("worker id")
    }

    /// The connected link state of every fixture deck.
    fn link() -> LinkState {
        LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        }
    }

    /// A deck model with the fixture worker's metadata upserted, as the
    /// host does before constructing a session.
    fn fixture_model() -> DeckModel {
        let mut model = DeckModel::default();
        model.upsert_worker(WorkerConfig::new(Self::worker(), "build-01", Self::link()));
        model
    }

    /// A connected manual-workspace deck over `viewers`, with the fixture
    /// workspace placing `IID`.
    pub(crate) fn manual(rpc: RpcConn<MemoryConn>, viewers: ViewerPackages) -> Self {
        Self::manual_with_workspace(rpc, viewers, &workspace())
    }

    /// A connected manual-workspace deck over `viewers` ingesting `root`.
    pub(crate) fn manual_with_workspace(
        rpc: RpcConn<MemoryConn>,
        viewers: ViewerPackages,
        root: &Node,
    ) -> Self {
        let mut model = Self::fixture_model();
        let mut session = DeckSession::new_with_manual_workspace(rpc, Self::worker(), &viewers);
        session
            .ingest_workspace(&mut model, root)
            .expect("workspace");
        Self {
            session,
            model,
            viewers,
        }
    }

    /// A connected deck over `viewers` whose platform state arrives only
    /// through real `/workspace` and `/projects` subscriptions.
    pub(crate) fn replicated(rpc: RpcConn<MemoryConn>, viewers: ViewerPackages) -> Self {
        let model = Self::fixture_model();
        let session = DeckSession::new(rpc, Self::worker(), &viewers);
        Self {
            session,
            model,
            viewers,
        }
    }

    /// Replaces the session with a fresh one on `rpc` borrowing the same
    /// model and viewer sources, as a host does across connections.
    pub(crate) fn rebind(&mut self, rpc: RpcConn<MemoryConn>) {
        self.session.rebind(rpc, &mut self.model);
    }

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

    /// Cancel-safe wakeup of the session.
    pub(crate) async fn ready(&mut self) {
        self.session.ready().await;
    }

    /// Driver futures produced since the last call.
    pub(crate) fn take_tasks(&mut self) -> Vec<lattice_deck_session::DeckTask> {
        self.session.take_tasks()
    }

    /// Whether an instance currently has a viewer attachment.
    pub(crate) fn is_attached(&self, iid: &InstanceId) -> bool {
        self.session.is_attached(iid)
    }

    /// Ingests one manual `/workspace` snapshot.
    pub(crate) fn ingest_workspace(
        &mut self,
        root: &Node,
    ) -> Result<(), lattice_deck_model::DeckModelError> {
        self.session.ingest_workspace(&mut self.model, root)
    }

    /// The current shell frame of the owned model.
    pub(crate) fn frame(&self) -> ShellFrame {
        self.model.shell_frame()
    }

    /// The owned deck model.
    pub(crate) const fn model(&self) -> &DeckModel {
        &self.model
    }

    /// The owned viewer sources.
    pub(crate) const fn viewers(&self) -> &ViewerPackages {
        &self.viewers
    }

    /// Ends this deck world and hands back the viewer sources, so the next
    /// world's session reuses every cached package (PP-65).
    pub(crate) fn into_viewers(self) -> ViewerPackages {
        self.viewers
    }
}

/// A connected deck over `viewers` with the fixture workspace placing `IID`.
pub(crate) fn session_with(rpc: RpcConn<MemoryConn>, viewers: ViewerPackages) -> Deck {
    Deck::manual(rpc, viewers)
}

/// A connected deck over `viewers` whose platform state arrives only
/// through real `/workspace` and `/projects` subscriptions.
pub(crate) fn replicated_session_with(rpc: RpcConn<MemoryConn>, viewers: ViewerPackages) -> Deck {
    Deck::replicated(rpc, viewers)
}

/// A connected deck that embeds the real demo package (PP-22) and knows the
/// demo state schema, with a fixture workspace placing `IID`.
pub(crate) fn demo_session(rpc: RpcConn<MemoryConn>) -> Deck {
    let mut viewers = sources(engine_compile(), no_deadline(), &[demo_package()]);
    viewers.register_schema(APP_ID, DEMO_SCHEMA);
    session_with(rpc, viewers)
}

/// The replicated counterpart of [`demo_session`], without manual fixture
/// ingestion.
pub(crate) fn replicated_demo_session(rpc: RpcConn<MemoryConn>) -> Deck {
    let mut viewers = sources(engine_compile(), no_deadline(), &[demo_package()]);
    viewers.register_schema(APP_ID, DEMO_SCHEMA);
    replicated_session_with(rpc, viewers)
}

/// Sync-state object node helper.
pub(crate) fn object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

/// Fixture `/workspace`: one placement of `IID` (temporary, ROADMAP R4).
pub(crate) fn workspace() -> Node {
    let placement = object(
        "placement",
        &[
            ("id", Node::string("placement-1")),
            ("instance", Node::string(IID)),
            ("surface", Node::string("main")),
        ],
    );
    let tab = object(
        "tab",
        &[
            ("id", Node::string("tab-1")),
            ("title", Node::string("Demo")),
            ("placements", Node::List(vec![placement])),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Demo session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

/// An empty schema-v1 `/workspace`.
pub(crate) fn empty_workspace() -> Node {
    object("workspace", &[("sessions", Node::List(Vec::new()))])
}

/// Fixture `/projects`: the project every fixture session belongs to.
pub(crate) fn projects() -> Node {
    let record = object(
        "project",
        &[
            ("name", Node::string("Demo project")),
            ("folder", Node::string("/work/demo")),
            ("created", Node::number(1.0).expect("finite")),
        ],
    );
    Node::Map(BTreeMap::from([(FIXTURE_PROJECT.to_owned(), record)]))
}

/// An empty schema-v1 `/projects` map.
pub(crate) fn empty_projects() -> Node {
    Node::Map(BTreeMap::new())
}

/// One schema-v1 directory record.
pub(crate) fn record(app: &str, phase: &str) -> Node {
    object(
        "instance",
        &[
            ("app", Node::string(app)),
            ("package", Node::string(&package_of(app).to_string())),
            ("mode", Node::string("worker")),
            ("phase", Node::string(phase)),
            ("params", Node::string("")),
            ("extension_points", Node::List(Vec::new())),
        ],
    )
}

pub(crate) fn directory(records: &[(&str, Node)]) -> Node {
    Node::Map(
        records
            .iter()
            .map(|(iid, record)| ((*iid).to_owned(), record.clone()))
            .collect::<BTreeMap<_, _>>(),
    )
}

pub(crate) fn placement_content(deck: &Deck) -> PlacementContent {
    deck.frame().workspace().sessions()[0].tabs()[0].placements()[0]
        .content()
        .clone()
}

/// Text of one demo text node in the shown placement, when it is ready.
pub(crate) fn shown_text(deck: &Deck, key: &str) -> Option<String> {
    let PlacementContent::Ready { nodes, .. } = placement_content(deck) else {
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

pub(crate) fn shown_count(deck: &Deck) -> Option<String> {
    shown_text(deck, KEY_COUNT)
}

pub(crate) fn shown_note(deck: &Deck) -> Option<String> {
    shown_text(deck, KEY_NOTE)
}

pub(crate) fn press(key: &str) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        iid(),
        ShellSurface::Main,
        key,
        InputEvent::Press,
    ))
}

pub(crate) fn submit(key: &str, text: &str) -> ShellInput {
    ShellInput::Viewer(ViewerInput::new(
        iid(),
        ShellSurface::Main,
        key,
        InputEvent::Submit {
            text: text.to_owned(),
        },
    ))
}

pub(crate) fn notice_of(deck: &Deck) -> Option<lattice_deck_model::InputNotice> {
    deck.frame().workspace().sessions()[0].tabs()[0].placements()[0]
        .notice()
        .cloned()
}
