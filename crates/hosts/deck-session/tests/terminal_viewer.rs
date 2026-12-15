//! Real built-in terminal package through the deck session: package
//! embedding, manifest-derived 1.1.0 viewer grants, cached settings snapshot
//! delivery, and the v1 `Terminal` render tree.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use common::{
    Deck, IID, Task, directory, engine_compile, iid, memory_pair, no_deadline, object,
    placement_content, poll_tasks, run_until, sources, workspace,
};
use lattice_app_package::Package;
use lattice_deck_model::PlacementContent;
use lattice_deck_session::AppSchema;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, RpcConn};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Node, decode_node};
use lattice_terminal_common::RunnerLogic;
use lattice_terminal_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, SCHEMA_VERSION, terminal_registry,
};
use lattice_view_tree::Widget;
use lattice_workspace::{INSTANCES_STREAM, instance_state_stream_name, instances_registry_v1};
use tokio::sync::mpsc;

fn terminal_record() -> Node {
    object(
        "instance",
        &[
            ("app", Node::string(APP_ID)),
            ("package", Node::string(CANONICAL_PACKAGE_ID.trim())),
            ("mode", Node::string("pane")),
            ("phase", Node::string("running")),
            ("params", Node::string("")),
            ("extension_points", Node::List(Vec::new())),
        ],
    )
}

fn terminal_state_node() -> Node {
    let runner = RunnerLogic::new().expect("terminal runner logic");
    let bytes = runner.state_bytes();
    decode_node(&bytes, &terminal_registry()).expect("terminal state node")
}

struct Worker {
    owner: Owner,
    router: OwnerRouter,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>) -> Self {
        let mut owner = Owner::new();
        owner
            .register_stream(StreamSpec::memory(
                INSTANCES_STREAM,
                1,
                1,
                directory(&[(IID, terminal_record())]),
                instances_registry_v1(),
            ))
            .expect("directory stream");
        owner
            .register_stream(StreamSpec::memory(
                instance_state_stream_name(&iid()),
                1,
                1,
                terminal_state_node(),
                terminal_registry(),
            ))
            .expect("terminal state stream");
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
            match next {
                Incoming::Call(_) => {
                    // No viewer action is sent in this test.
                }
                Incoming::Channel(channel) => {
                    let driver = self
                        .router
                        .accept_channel(&mut self.owner, channel)
                        .expect("sync channel");
                    self.tasks.push(Box::pin(async move {
                        drop(driver.serve().await);
                    }));
                }
            }
        }
        self.router.pump(&mut self.owner).expect("owner pump");
    }
}

struct World {
    deck: Deck,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new() -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let package = Package::decode(PACKAGE_BYTES).expect("committed terminal package");
        let mut viewers = sources(engine_compile(), no_deadline(), &[package]);
        viewers.register_schema(
            APP_ID,
            AppSchema {
                schema_version: SCHEMA_VERSION,
                registry: terminal_registry,
            },
        );
        Self {
            deck: Deck::manual_with_workspace(deck_rpc, viewers, &workspace()),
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

    fn until(&mut self, case: &str, mut done: impl FnMut(&Self) -> bool) {
        run_until(case, || {
            self.step();
            done(self)
        });
    }
}

#[test]
fn terminal_package_compiles_delivers_settings_and_renders_v1_terminal() {
    let mut world = World::new();
    world.until("terminal-rendered", |world| {
        matches!(
            placement_content(&world.deck),
            PlacementContent::Ready { .. }
        )
    });
    let PlacementContent::Ready { app, nodes } = placement_content(&world.deck) else {
        panic!("case=ready");
    };
    assert_eq!(app, APP_ID, "case=app");
    let terminal = nodes
        .iter()
        .find(|node| node.key == "terminal")
        .expect("terminal root node");
    let Widget::Terminal {
        cols,
        rows,
        lines,
        cursor,
        font_size,
    } = &terminal.widget
    else {
        panic!("case=terminal-widget got {:?}", terminal.widget);
    };
    assert_eq!((*cols, *rows), (80, 24), "case=grid-size");
    assert_eq!(*font_size, 13, "case=settings-default-font-size");
    assert_eq!(lines.len(), 24, "case=line-count");
    assert!(cursor.row < 24 && cursor.col < 80, "case=cursor-bounds");
}
