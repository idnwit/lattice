//! A viewer render that fails the VE-29 gate blocks input until the next
//! accepted render, while the last accepted tree stays shown (IE-48).
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use common::{
    Deck, Task, directory, memory_pair, no_deadline, notice_of, object, package_of,
    placement_content, poll_tasks, record, run_until, viewer_packages,
};
use lattice_deck_bridge::{ViewerDriver, ViewerFactory};
use lattice_deck_model::{PlacementContent, ShellInput, ShellSurface, ViewerInput};
use lattice_deck_session::DeckViewer;
use lattice_demo_package::{APP_ID, SCHEMA_VERSION, demo_registry};
use lattice_input_events::InputEvent;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, RpcConn};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};
use lattice_view_tree::{ViewNode, ViewTree, Widget, encode_tree};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{Action, RenderEnv};
use lattice_workspace::{INSTANCES_STREAM, instance_state_stream_name, instances_registry_v1};
use tokio::sync::mpsc;

const KEY_INCREMENT: &str = "increment";

fn state(count: f64, note: &str) -> Node {
    object(
        "demo_state",
        &[
            ("count", Node::number(count).expect("finite")),
            ("note", Node::string(note)),
        ],
    )
}

fn root_set(node: Node) -> Batch {
    Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))])
}

fn valid_tree() -> Vec<u8> {
    encode_tree(&ViewTree {
        vocabulary_version: 0,
        nodes: vec![
            ViewNode {
                key: "root".to_owned(),
                parent: None,
                widget: Widget::Column { gap: 0, grow: true },
            },
            ViewNode {
                key: KEY_INCREMENT.to_owned(),
                parent: Some("root".to_owned()),
                widget: Widget::Button {
                    label: "+".to_owned(),
                    enabled: true,
                },
            },
        ],
    })
}

struct ScriptedFactory {
    tree: Vec<u8>,
}

struct ScriptedViewer {
    tree: Vec<u8>,
    state: Vec<u8>,
}

impl ViewerFactory for ScriptedFactory {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        Ok(Box::new(ScriptedViewer {
            tree: self.tree.clone(),
            state: Vec::new(),
        }))
    }
}

impl ViewerDriver for ScriptedViewer {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.state = state.to_vec();
        Ok(())
    }

    fn render(&mut self, _env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        if self.state.windows(3).any(|window| window == b"bad") {
            Ok(Vec::new())
        } else {
            Ok(self.tree.clone())
        }
    }

    fn handle(&mut self, _event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        Ok(Vec::new())
    }

    fn is_dead(&self) -> bool {
        false
    }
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
                directory(&[(common::IID, record(APP_ID, "running"))]),
                instances_registry_v1(),
            ))
            .expect("directory stream");
        owner
            .register_stream(StreamSpec::memory(
                instance_state_stream_name(&common::iid()),
                1,
                1,
                state(0.0, "good"),
                demo_registry(),
            ))
            .expect("state stream");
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

    fn set_note(&mut self, note: &str) {
        self.owner
            .apply(
                &instance_state_stream_name(&common::iid()),
                &root_set(state(0.0, note)),
            )
            .expect("state commit");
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
        let mut viewers = viewer_packages(no_deadline());
        viewers.register_viewer(
            package_of(APP_ID),
            APP_ID,
            DeckViewer {
                factory: std::sync::Arc::new(ScriptedFactory { tree: valid_tree() }),
                schema_version: SCHEMA_VERSION,
                registry: demo_registry,
            },
        );
        let deck = Deck::manual_with_workspace(deck_rpc, viewers, &common::workspace());
        Self {
            deck,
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

    fn press_input(
        &mut self,
    ) -> Result<lattice_deck_session::InputOutcome, lattice_deck_session::SessionInputError> {
        self.deck.input(ShellInput::Viewer(ViewerInput::new(
            common::iid(),
            ShellSurface::Main,
            KEY_INCREMENT,
            InputEvent::Press,
        )))
    }
}

#[test]
fn malformed_render_blocks_input_until_next_accepted_render() {
    let mut world = World::new();
    run_until("initial-ready", || {
        world.step();
        matches!(
            placement_content(&world.deck),
            PlacementContent::Ready { .. }
        )
    });
    world.press_input().expect("baseline accepts input");

    world.worker.set_note("bad");
    world.settle();
    assert!(
        matches!(
            placement_content(&world.deck),
            PlacementContent::Ready { .. }
        ),
        "malformed render preserves the shown baseline"
    );
    let refused = world.press_input().expect_err("malformed blocks input");
    assert_eq!(refused.code(), "deck.input_no_accepted_tree");
    let notice = notice_of(&world.deck).expect("refusal notice");
    assert_eq!(notice.labels(), [KEY_INCREMENT]);
    assert_eq!(notice.class_tokens(), [Some("press")]);

    world.worker.set_note("good again");
    world.settle();
    world
        .press_input()
        .expect("accepted render clears the input block");
    assert!(
        notice_of(&world.deck).is_some(),
        "notice remains until dismissed"
    );
}
