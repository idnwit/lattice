//! Render environment and extension composition through a deck session.
//!
//! A scripted worker serves `/instances` and one state stream per instance.
//! The deck runs a test-only WASM viewer that echoes its `RenderEnv` into
//! every surface it renders, so each assertion reads the environment the
//! viewer received from the shown shell frame.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};

use common::{
    FIXTURE_PROJECT, Task, directory, memory_pair, no_deadline, object, package_of, poll_tasks,
    run_until, viewer_packages,
};
use lattice_deck_model::{
    ChromeInput, ExtensionFragment, LinkPath, LinkState, PlacementContent, ShellInput, WorkerId,
};
use lattice_deck_session::{DeckSession, DeckViewer};
use lattice_demo_package::{SCHEMA_VERSION, demo_registry};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, RpcConn};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};
use lattice_view_tree::{ViewNode, Widget};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, instance_state_stream_name, instances_registry_v1,
};
use tokio::sync::mpsc;

const ALPHA: &str = "dev.test.alpha";
const BETA: &str = "dev.test.beta";
/// App of the instance with the shape-invalid `tools` fragment.
const BAD: &str = "dev.test.bad";

const IID_A: &str = "1111111111111111aaaaaaaaaaaaaaaa";
const IID_B: &str = "2222222222222222bbbbbbbbbbbbbbbb";
const IID_W: &str = "3333333333333333cccccccccccccccc";
const IID_LOW: &str = "00000000000000000000000000000000";
const IID_HIGH: &str = "ffffffffffffffffffffffffffffffff";
const PROJECT_1: &str = "0000000000000000000000000000000a";
const PROJECT_2: &str = "0000000000000000000000000000000b";
const PROJECT_3: &str = "0000000000000000000000000000000c";

/// Test-only viewer component (`fixtures/regen.sh`): it spells its
/// `RenderEnv` as `p=…;fi=…;fp=…` on the main surface and in `tools` and
/// `statusbar` fragments; state holding `bad-tools` puts an `Input` into the
/// `tools` fragment.
const ECHO_VIEWER: &[u8] = include_bytes!("../fixtures/echo-viewer.component.wasm");

/// Instance whose committed state selects the shape-invalid `tools` fragment.
const IID_BAD: &str = "4444444444444444dddddddddddddddd";

fn iid(value: &str) -> InstanceId {
    InstanceId::new(value).expect("valid iid")
}

fn record(app: &str, mode: &str, project: Option<&str>, phase: &str, points: &[&str]) -> Node {
    let mut fields = vec![
        ("app", Node::string(app)),
        ("package", Node::string(&package_of(app).to_string())),
        ("mode", Node::string(mode)),
        ("phase", Node::string(phase)),
        ("params", Node::string("")),
        (
            "extension_points",
            Node::List(points.iter().map(|point| Node::string(point)).collect()),
        ),
    ];
    if let Some(project) = project {
        fields.push(("project", Node::string(project)));
    }
    object("instance", &fields)
}

fn demo_state(note: &str) -> Node {
    object(
        "demo_state",
        &[
            ("count", Node::number(0.0).expect("finite")),
            ("note", Node::string(note)),
        ],
    )
}

/// `/workspace` with one tab placing `IID_A` and `IID_B`.
fn workspace() -> Node {
    workspace_placing(&[("p-a", IID_A), ("p-b", IID_B)])
}

/// `/workspace` with one tab holding `placements` as (placement id, iid).
fn workspace_placing(placements: &[(&str, &str)]) -> Node {
    let placement = |id: &str, instance: &str| {
        object(
            "placement",
            &[
                ("id", Node::string(id)),
                ("instance", Node::string(instance)),
                ("surface", Node::string("main")),
            ],
        )
    };
    let tab = object(
        "tab",
        &[
            ("id", Node::string("tab-1")),
            ("title", Node::string("Tab")),
            (
                "placements",
                Node::List(
                    placements
                        .iter()
                        .map(|(id, instance)| placement(id, instance))
                        .collect(),
                ),
            ),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("project", Node::string(FIXTURE_PROJECT)),
            ("title", Node::string("Session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

/// Scripted worker: `/instances` plus one demo-schema state stream per iid.
struct Worker {
    owner: Owner,
    router: OwnerRouter,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, initial: Node, iids: &[&str]) -> Self {
        let mut owner = Owner::new();
        owner
            .register_stream(StreamSpec::memory(
                INSTANCES_STREAM,
                1,
                1,
                initial,
                instances_registry_v1(),
            ))
            .expect("directory stream");
        for value in iids {
            owner
                .register_stream(StreamSpec::memory(
                    instance_state_stream_name(&iid(value)),
                    1,
                    SCHEMA_VERSION,
                    demo_state(if *value == IID_BAD { "bad-tools" } else { "" }),
                    demo_registry(),
                ))
                .expect("state stream");
        }
        let (incoming_tx, incoming) = mpsc::channel(16);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            owner,
            router: OwnerRouter::new(),
            incoming,
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            if let Incoming::Channel(channel) = next {
                let driver = self
                    .router
                    .accept_channel(&mut self.owner, channel)
                    .expect("sync channel");
                self.tasks.push(Box::pin(async move {
                    drop(driver.serve().await);
                }));
            }
        }
        self.router.pump(&mut self.owner).expect("owner pump");
    }

    fn set_directory(&mut self, root: Node) {
        let batch = Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(root))]);
        self.owner
            .apply(INSTANCES_STREAM, &batch)
            .expect("directory commit");
    }
}

struct World {
    deck: DeckSession<MemoryConn>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new(initial: Node, iids: &[&str]) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let worker_id = WorkerId::new("worker-a").expect("worker id");
        let link = LinkState::Connected {
            path: LinkPath::Direct,
            rtt_ms: 1,
        };
        let mut viewers = viewer_packages(no_deadline());
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let viewer = Arc::new(engine.compile_viewer(ECHO_VIEWER).expect("echo viewer"));
        for app in [ALPHA, BETA, BAD] {
            viewers.register_viewer(
                package_of(app),
                app,
                DeckViewer {
                    factory: viewer.clone(),
                    schema_version: SCHEMA_VERSION,
                    registry: demo_registry,
                },
            );
        }
        let mut deck =
            DeckSession::new_with_manual_workspace(deck_rpc, worker_id, "build-01", link, viewers);
        deck.ingest_workspace(&workspace()).expect("workspace");
        Self {
            deck,
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, initial, iids),
        }
    }

    fn step(&mut self) {
        self.worker.step();
        for task in self.deck.take_tasks() {
            self.deck_tasks.push(task);
        }
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
    }

    fn until(&mut self, case: &str, mut done: impl FnMut(&Self) -> bool) {
        run_until(case, || {
            self.step();
            done(self)
        });
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            self.step();
        }
    }

    fn focus(&mut self, placement: &str) {
        self.deck
            .input(ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: placement.to_owned(),
            }))
            .expect("focus");
    }

    /// Environment shown by the main surface of the placement of `instance`.
    fn main_env(&self, instance: &str) -> Option<String> {
        let frame = self.deck.frame();
        let placement = frame.workspace().sessions()[0].tabs()[0]
            .placements()
            .iter()
            .find(|placement| placement.instance().as_str() == instance)?
            .clone();
        let PlacementContent::Ready { nodes, .. } = placement.content() else {
            return None;
        };
        leaf_text(nodes, "env")
    }

    /// Environment shown by the `tools` fragment of `instance`.
    fn tools_env(&self, instance: &str) -> Option<String> {
        let frame = self.deck.frame();
        let fragment = frame
            .tools_panel()
            .iter()
            .find(|fragment| fragment.instance().as_str() == instance)?;
        leaf_text(fragment.nodes(), "tools-env")
    }

    fn wait_env(
        &mut self,
        case: &str,
        read: fn(&Self, &str) -> Option<String>,
        at: &str,
        want: &str,
    ) {
        self.until(case, |world| read(world, at).as_deref() == Some(want));
    }
}

fn leaf_text(nodes: &[ViewNode], key: &str) -> Option<String> {
    nodes
        .iter()
        .find(|node| node.key == key)
        .and_then(|node| match &node.widget {
            Widget::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
}

fn order(fragments: &[ExtensionFragment]) -> Vec<(String, String)> {
    fragments
        .iter()
        .map(|fragment| {
            (
                fragment.app().to_owned(),
                fragment.instance().as_str().to_owned(),
            )
        })
        .collect()
}

fn env_directory(b_project: &str, w_phase: &str) -> Node {
    directory(&[
        (
            IID_A,
            record(ALPHA, "project", Some(PROJECT_1), "running", &[]),
        ),
        (
            IID_B,
            record(ALPHA, "project", Some(b_project), "running", &[]),
        ),
        (IID_W, record(BETA, "worker", None, w_phase, &["tools"])),
    ])
}

#[test]
fn render_env_carries_the_instance_project_and_focus_context() {
    let mut world = World::new(env_directory(PROJECT_2, "running"), &[IID_A, IID_B, IID_W]);
    // FC-9: no focus context yet, so only the own project binding is set.
    world.wait_env(
        "a-unfocused",
        World::main_env,
        IID_A,
        &format!("p={PROJECT_1};fi=-;fp=-"),
    );
    world.wait_env("w-unfocused", World::tools_env, IID_W, "p=-;fi=-;fp=-");
    world.focus("p-a");
    // FC-10: a focus change re-renders without a worker round trip.
    let focused_a = format!("fi={IID_A};fp={PROJECT_1}");
    world.wait_env(
        "a-focused",
        World::main_env,
        IID_A,
        &format!("p={PROJECT_1};{focused_a}"),
    );
    world.wait_env(
        "b-sees-a",
        World::main_env,
        IID_B,
        &format!("p={PROJECT_2};{focused_a}"),
    );
    world.wait_env(
        "w-sees-a",
        World::tools_env,
        IID_W,
        &format!("p=-;{focused_a}"),
    );
    world.focus("p-b");
    let focused_b = format!("fi={IID_B};fp={PROJECT_2}");
    world.wait_env(
        "b-focused",
        World::main_env,
        IID_B,
        &format!("p={PROJECT_2};{focused_b}"),
    );
    world.wait_env(
        "w-sees-b",
        World::tools_env,
        IID_W,
        &format!("p=-;{focused_b}"),
    );
}

#[test]
fn a_project_binding_change_reaches_the_render_env() {
    let mut world = World::new(env_directory(PROJECT_2, "running"), &[IID_A, IID_B, IID_W]);
    world.focus("p-b");
    world.wait_env(
        "before",
        World::main_env,
        IID_B,
        &format!("p={PROJECT_2};fi={IID_B};fp={PROJECT_2}"),
    );
    world
        .worker
        .set_directory(env_directory(PROJECT_3, "running"));
    // FC-4: the focused project follows the focused instance's binding.
    let want = format!("p={PROJECT_3};fi={IID_B};fp={PROJECT_3}");
    world.wait_env("b-moved", World::main_env, IID_B, &want);
    world.wait_env(
        "w-follows",
        World::tools_env,
        IID_W,
        &format!("p=-;fi={IID_B};fp={PROJECT_3}"),
    );
}

#[test]
fn extension_only_viewers_follow_the_directory_attachment_table() {
    let pane = "6666666666666666dddddddddddddddd";
    let plain = "5555555555555555eeeeeeeeeeeeeeee";
    let initial = directory(&[
        (IID_W, record(BETA, "worker", None, "running", &["tools"])),
        // ID-14 table: a pane instance never gets an extension-only viewer.
        (pane, record(BETA, "pane", None, "running", &["tools"])),
        // No placement and no declared point: nothing needs a viewer.
        (plain, record(BETA, "worker", None, "running", &[])),
    ]);
    let mut world = World::new(initial, &[IID_W, pane, plain]);
    world.wait_env("w-shown", World::tools_env, IID_W, "p=-;fi=-;fp=-");
    world.settle();
    assert!(world.deck.is_attached(&iid(IID_W)), "case=worker-attached");
    assert!(
        !world.deck.is_attached(&iid(pane)),
        "case=pane-not-attached"
    );
    assert!(
        !world.deck.is_attached(&iid(plain)),
        "case=plain-not-attached"
    );
    // ID-17: leaving the live phases detaches the extension-only viewer.
    world.worker.set_directory(directory(&[(
        IID_W,
        record(BETA, "worker", None, "failed", &["tools"]),
    )]));
    world.until("w-detached", |world| !world.deck.is_attached(&iid(IID_W)));
    assert!(
        world.deck.frame().tools_panel().is_empty(),
        "case=no-fragment"
    );
}

#[test]
fn extension_items_order_by_app_id_then_instance_id() {
    let initial = directory(&[
        (IID_LOW, record(BETA, "worker", None, "running", &["tools"])),
        (
            IID_HIGH,
            record(ALPHA, "worker", None, "running", &["tools"]),
        ),
        (IID_W, record(ALPHA, "worker", None, "running", &["tools"])),
    ]);
    let mut world = World::new(initial, &[IID_LOW, IID_HIGH, IID_W]);
    world.until("three-items", |world| {
        world.deck.frame().tools_panel().len() == 3
    });
    // EX-35, EX-36: one item per instance; app id first, then instance id.
    let want = [(ALPHA, IID_W), (ALPHA, IID_HIGH), (BETA, IID_LOW)]
        .map(|(app, iid)| (app.to_owned(), iid.to_owned()));
    assert_eq!(order(world.deck.frame().tools_panel()), want);
}

#[test]
fn a_shape_invalid_fragment_renders_nothing_while_others_render() {
    let initial = directory(&[
        (
            IID_BAD,
            record(BAD, "worker", None, "running", &["statusbar", "tools"]),
        ),
        (
            IID_W,
            record(BETA, "worker", None, "running", &["statusbar", "tools"]),
        ),
    ]);
    let mut world = World::new(initial, &[IID_BAD, IID_W]);
    world.until("status-items", |world| {
        world.deck.frame().status_bar().len() == 2
    });
    // EX-13, EX-14: the bad `tools` fragment renders nothing; its valid
    // `statusbar` fragment and the other instance's fragments still render.
    let frame = world.deck.frame();
    assert_eq!(
        order(frame.tools_panel()),
        [(BETA.to_owned(), IID_W.to_owned())],
        "case=tools"
    );
    assert_eq!(
        order(frame.status_bar()),
        [(BAD, IID_BAD), (BETA, IID_W)].map(|(app, iid)| (app.to_owned(), iid.to_owned())),
        "case=statusbar"
    );
}

#[test]
fn a_detached_pane_viewer_leaves_no_fragment() {
    let initial = directory(&[(IID_A, record(ALPHA, "pane", None, "running", &["tools"]))]);
    let mut world = World::new(initial, &[IID_A]);
    world.focus("p-a");
    let focused = format!("p=-;fi={IID_A};fp=-");
    world.wait_env("pane-fragment", World::tools_env, IID_A, &focused);
    // ID-38: without its placement the pane instance loses its viewer, and
    // nothing that viewer rendered may stay on screen.
    world
        .deck
        .ingest_workspace(&workspace_placing(&[]))
        .expect("workspace");
    world.until("detached", |world| !world.deck.is_attached(&iid(IID_A)));
    world.settle();
    assert!(
        world.deck.frame().tools_panel().is_empty(),
        "case=no-frozen-fragment"
    );
}

#[test]
fn a_focus_change_wakes_the_session() {
    let mut world = World::new(env_directory(PROJECT_2, "running"), &[IID_A, IID_B, IID_W]);
    world.wait_env(
        "shown",
        World::main_env,
        IID_A,
        &format!("p={PROJECT_1};fi=-;fp=-"),
    );
    world.settle();
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        pin!(world.deck.ready()).poll(&mut cx).is_pending(),
        "case=idle"
    );
    world.focus("p-a");
    // FC-10: the re-render waits on the next pump, so the owner must wake.
    assert!(
        pin!(world.deck.ready()).poll(&mut cx).is_ready(),
        "case=woken"
    );
}
