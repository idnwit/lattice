//! Viewer trap isolation on one deck (R5 exit check 2): a test-only viewer
//! whose `render` or `load` always traps sits beside the real demo viewer. Its
//! placement shows the failed placeholder (WR-49) and stays failed after
//! `MAX_VIEWER_TRAPS` (WR-58); the demo placement keeps rendering.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::sync::Arc;

use common::{Task, directory, memory_pair, object, poll_tasks, record, run_until};
use lattice_deck_model::{LinkPath, LinkState, PlacementContent, WorkerId};
use lattice_deck_session::{DeckSession, DeckViewer};
use lattice_demo_package::{APP_ID, SCHEMA_VERSION, VIEWER_COMPONENT, demo_registry};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, RpcConn};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};
use lattice_view_tree::Widget;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::MAX_VIEWER_TRAPS;
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, instance_state_stream_name, instances_registry_v1,
};
use tokio::sync::mpsc;

/// Test-only render-trap viewer; see `fixtures/README.md`.
const RENDER_TRAP_VIEWER: &[u8] = include_bytes!("fixtures/bin/render-trap-viewer.component.wasm");
/// Test-only load-trap viewer; see `fixtures/README.md`.
const LOAD_TRAP_VIEWER: &[u8] = include_bytes!("fixtures/bin/load-trap-viewer.component.wasm");
const CRASH_APP: &str = "dev.lattice.crash";
const DEMO_IID: &str = "00000000000000000000000000000001";
const CRASH_IID: &str = "00000000000000000000000000000002";
const DEMO_PLACEMENT: usize = 0;
const CRASH_PLACEMENT: usize = 1;

fn iid(text: &str) -> InstanceId {
    InstanceId::new(text).expect("valid iid")
}

fn demo_state(count: f64) -> Node {
    object(
        "demo_state",
        &[
            ("count", Node::number(count).expect("finite")),
            ("note", Node::string("")),
        ],
    )
}

fn root_set(node: Node) -> Batch {
    Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))])
}

/// Raw worker side: `/instances` plus one demo-schema state stream per
/// instance; both viewers read the demo state schema.
struct Worker {
    owner: Owner,
    router: OwnerRouter,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>) -> Self {
        let mut owner = Owner::new();
        let records = directory(&[
            (DEMO_IID, record(APP_ID, "running")),
            (CRASH_IID, record(CRASH_APP, "running")),
        ]);
        owner
            .register_stream(StreamSpec::memory(
                INSTANCES_STREAM,
                1,
                1,
                records,
                instances_registry_v1(),
            ))
            .expect("directory stream");
        for text in [DEMO_IID, CRASH_IID] {
            owner
                .register_stream(StreamSpec::memory(
                    instance_state_stream_name(&iid(text)),
                    1,
                    1,
                    demo_state(0.0),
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
            // This worker serves sync channels only; no intent is sent.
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

    fn set_state(&mut self, text: &str, count: f64) {
        self.owner
            .apply(
                &instance_state_stream_name(&iid(text)),
                &root_set(demo_state(count)),
            )
            .expect("state commit");
    }
}

/// Fixture `/workspace`: one tab placing the demo, then the crash instance.
fn workspace() -> Node {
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
            ("title", Node::string("Crash")),
            (
                "placements",
                Node::List(vec![
                    placement("placement-demo", DEMO_IID),
                    placement("placement-crash", CRASH_IID),
                ]),
            ),
        ],
    );
    let session = object(
        "session",
        &[
            ("id", Node::string("session-1")),
            ("title", Node::string("Crash session")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn deck(rpc: RpcConn<MemoryConn>, crash_viewer: &[u8]) -> DeckSession<MemoryConn> {
    let worker = WorkerId::new("worker-a").expect("worker id");
    let link = LinkState::Connected {
        path: LinkPath::Direct,
        rtt_ms: 1,
    };
    let mut session = DeckSession::new(rpc, worker, "build-01", link);
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    for (app, bytes) in [(APP_ID, VIEWER_COMPONENT), (CRASH_APP, crash_viewer)] {
        let factory = engine.compile_viewer(bytes).expect("viewer");
        session.register_viewer(
            app,
            DeckViewer {
                factory: Arc::new(factory),
                schema_version: SCHEMA_VERSION,
                registry: demo_registry,
            },
        );
    }
    session.ingest_workspace(&workspace()).expect("workspace");
    session
}

struct World {
    deck: DeckSession<MemoryConn>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new(crash_viewer: &[u8]) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        Self {
            deck: deck(deck_rpc, crash_viewer),
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc),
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

    fn settle(&mut self) {
        for _ in 0..200 {
            self.step();
        }
    }

    fn content(&self, index: usize) -> PlacementContent {
        self.deck.frame().workspace().sessions()[0].tabs()[0].placements()[index]
            .content()
            .clone()
    }

    fn demo_shows(&self, want: &str) -> bool {
        let PlacementContent::Ready { nodes, .. } = self.content(DEMO_PLACEMENT) else {
            return false;
        };
        nodes
            .iter()
            .any(|node| matches!(&node.widget, Widget::Text { text, .. } if text == want))
    }

    fn until_demo_shows(&mut self, want: &str) {
        run_until(want, || {
            self.step();
            self.demo_shows(want)
        });
    }

    fn crash_failed(&self) -> bool {
        self.content(CRASH_PLACEMENT)
            == PlacementContent::Unavailable {
                app: CRASH_APP.to_owned(),
            }
    }

    fn assert_crash_failed(&self, case: &str) {
        assert_eq!(
            self.content(CRASH_PLACEMENT),
            PlacementContent::Unavailable {
                app: CRASH_APP.to_owned()
            },
            "case={case}"
        );
    }
}

/// One trapping viewer beside the demo: its placement shows the failed
/// placeholder and stays failed; the demo placement keeps rendering.
fn trap_fails_only_its_placement(crash_viewer: &[u8]) {
    let mut world = World::new(crash_viewer);
    world.until_demo_shows("Count: 0");
    run_until("first-trap", || {
        world.step();
        world.crash_failed()
    });
    assert!(world.deck.is_attached(&iid(CRASH_IID)), "case=attached");

    // WR-51: each new committed position re-creates the viewer once, until
    // WR-58 stops re-creation at the trap budget.
    for count in 1..=MAX_VIEWER_TRAPS {
        world.worker.set_state(CRASH_IID, f64::from(count));
        world.settle();
        world.assert_crash_failed(&format!("trap-{count}"));
    }

    world.worker.set_state(DEMO_IID, 5.0);
    world.until_demo_shows("Count: 5");
    world.assert_crash_failed("after-demo-update");
}

#[test]
fn viewer_render_trap_fails_only_its_placement() {
    trap_fails_only_its_placement(RENDER_TRAP_VIEWER);
}

#[test]
fn viewer_load_trap_fails_only_its_placement() {
    trap_fails_only_its_placement(LOAD_TRAP_VIEWER);
}
