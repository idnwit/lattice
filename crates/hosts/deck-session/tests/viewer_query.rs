//! 1.1.0 viewer query lifecycle through the deck session: pending query
//! surfacing, one-shot worker call, query-result delivery, failed-call
//! `None`, and render/input continuing while a query is pending
//! (WH-67, WH-68).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, mpsc::sync_channel};

use bytes::Bytes;
use common::{
    Deck, IID, Task, directory, iid, memory_pair, no_deadline, placement_content, poll_tasks,
    press, record, run_until, viewer_packages, workspace,
};
use lattice_app_package::SettingsSnapshot;
use lattice_deck_bridge::{
    DeckViewerHost, EffectDispatcher, EffectOrigin, ViewerDriver, ViewerFactory,
};
use lattice_deck_model::{ChromeInput, PlacementContent, ShellInput};
use lattice_deck_session::{DeckViewer, InputOutcome};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::OwnerRouter;
use lattice_sync_owner::{Owner, StreamSpec};
use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path, Registry};
use lattice_view_tree::{ViewNode, ViewTree, Widget, encode_tree};
use lattice_wasm_engine::{ViewerHost, WasmEngineError};
use lattice_wasm_runtime::{
    Action, EffectCall, MAX_QUERY_RESPONSE_BYTES, RenderEnv, encode_string,
};
use lattice_workspace::{INSTANCES_STREAM, instance_state_stream_name, instances_registry_v1};
use tokio::sync::{mpsc, oneshot};

const APP: &str = "dev.test.query";
const QUERY: &str = "scrollback_before";
const INPUT_KEY: &str = "go";

#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Load,
    SettingsChanged,
    Render,
    Handle,
    QueryResult {
        method: String,
        response: Option<Vec<u8>>,
    },
}

struct FakeDriver {
    events: std::sync::mpsc::SyncSender<Seen>,
    pending: Option<(String, Vec<u8>)>,
    trap_next_render: bool,
}

impl FakeDriver {
    fn observe(&self, seen: Seen) {
        self.events
            .send(seen)
            .expect("test observation receiver remains alive");
    }

    fn tree() -> Vec<u8> {
        encode_tree(&ViewTree {
            vocabulary_version: 0,
            nodes: vec![
                ViewNode {
                    key: "root".to_owned(),
                    parent: None,
                    widget: Widget::Column { gap: 0, grow: true },
                },
                ViewNode {
                    key: INPUT_KEY.to_owned(),
                    parent: Some("root".to_owned()),
                    widget: Widget::Button {
                        label: "Go".to_owned(),
                        enabled: true,
                    },
                },
            ],
        })
    }
}

impl ViewerDriver for FakeDriver {
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.observe(Seen::Load);
        self.trap_next_render = state.windows(4).any(|window| window == b"boom");
        Ok(())
    }

    fn render(&mut self, _env: &RenderEnv) -> Result<Vec<u8>, WasmEngineError> {
        self.observe(Seen::Render);
        if self.trap_next_render {
            return Err(WasmEngineError::Trap);
        }
        Ok(Self::tree())
    }

    fn handle(&mut self, _event: &[u8]) -> Result<Vec<Action>, WasmEngineError> {
        self.observe(Seen::Handle);
        if self.pending.is_none() {
            self.pending = Some((QUERY.to_owned(), b"request".to_vec()));
        }
        Ok(Vec::new())
    }

    fn is_dead(&self) -> bool {
        false
    }

    fn settings_changed(&mut self) -> Result<(), WasmEngineError> {
        self.observe(Seen::SettingsChanged);
        Ok(())
    }

    fn pending_query(&self) -> Option<(String, Vec<u8>)> {
        self.pending.clone()
    }

    fn query_result(
        &mut self,
        method: &str,
        response: Option<&[u8]>,
    ) -> Result<(), WasmEngineError> {
        self.observe(Seen::QueryResult {
            method: method.to_owned(),
            response: response.map(<[u8]>::to_vec),
        });
        self.pending = None;
        Ok(())
    }
}

struct FakeFactory {
    events: std::sync::mpsc::SyncSender<Seen>,
}

impl ViewerFactory for FakeFactory {
    fn instantiate_viewer(&self) -> Result<Box<dyn ViewerDriver>, WasmEngineError> {
        Ok(Box::new(FakeDriver {
            events: self.events.clone(),
            pending: None,
            trap_next_render: false,
        }))
    }
}

type CallReply = oneshot::Sender<Result<Vec<u8>, ()>>;

struct Worker {
    owner: Owner,
    router: OwnerRouter,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    calls: mpsc::Receiver<(String, Vec<u8>, CallReply)>,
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
                directory(&[(IID, record(APP, "running"))]),
                instances_registry_v1(),
            ))
            .expect("directory stream");
        owner
            .register_stream(StreamSpec::memory(
                instance_state_stream_name(&iid()),
                1,
                1,
                Node::Map(BTreeMap::new()),
                Registry::new(),
            ))
            .expect("state stream");
        let (calls_tx, calls) = mpsc::channel(16);
        let mut methods = MethodRouter::new();
        methods.register_unary_prefix("app", move |method: String, payload: Bytes| {
            let calls_tx = calls_tx.clone();
            async move {
                let (reply, answer) = oneshot::channel();
                calls_tx
                    .send((method.clone(), payload.to_vec(), reply))
                    .await
                    .expect("calls channel");
                match answer.await {
                    Ok(Ok(bytes)) => Ok(Bytes::from(bytes)),
                    Ok(Err(())) | Err(_) => Err(RpcError::UnknownMethod(method)),
                }
            }
        });
        let (incoming_tx, incoming) = mpsc::channel(16);
        let accept_tx = incoming_tx;
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if accept_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            owner,
            router: OwnerRouter::new(),
            methods: Rc::new(methods),
            incoming,
            calls,
            tasks: vec![accept],
        }
    }

    fn set_state(&mut self, text: &str) {
        let node = Node::Map(BTreeMap::from([("value".to_owned(), Node::string(text))]));
        let batch = Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))]);
        self.owner
            .apply(&instance_state_stream_name(&iid()), &batch)
            .expect("state commit");
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    let methods = Rc::clone(&self.methods);
                    self.tasks.push(Box::pin(async move {
                        drop(methods.dispatch(call).await);
                    }));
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
    events: std::sync::mpsc::Receiver<Seen>,
    seen: Vec<Seen>,
}

impl World {
    fn new() -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let (events_tx, events) = sync_channel(64);
        let factory = FakeFactory { events: events_tx };
        let mut viewers = viewer_packages(no_deadline());
        viewers.register_viewer(
            common::package_of(APP),
            APP,
            DeckViewer {
                factory: Arc::new(factory),
                schema_version: 1,
                registry: Registry::new,
            },
        );
        Self {
            deck: Deck::manual_with_workspace(deck_rpc, viewers, &workspace()),
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc),
            events,
            seen: Vec::new(),
        }
    }

    fn step(&mut self) {
        self.worker.step();
        for task in self.deck.take_tasks() {
            self.deck_tasks.push(task);
        }
        poll_tasks(&mut self.deck_tasks);
        self.deck.pump();
        while let Ok(seen) = self.events.try_recv() {
            self.seen.push(seen);
        }
    }

    fn until(&mut self, case: &str, mut done: impl FnMut(&mut Self) -> bool) {
        run_until(case, || {
            self.step();
            done(self)
        });
    }

    fn take_seen(&mut self) -> Vec<Seen> {
        std::mem::take(&mut self.seen)
    }

    fn next_call(&mut self) -> (String, Vec<u8>, CallReply) {
        let mut call = None;
        self.until("worker-query-call", |world| {
            call = world.worker.calls.try_recv().ok();
            call.is_some()
        });
        call.expect("query call arrived")
    }
}

fn query_ready(deck: &Deck) -> bool {
    matches!(placement_content(deck), PlacementContent::Ready { .. })
}

#[expect(
    clippy::too_many_lines,
    reason = "one scripted walk covers query pending, concurrent render/input, response delivery, and render"
)]
#[test]
fn viewer_query_round_trips_through_worker_call_and_query_result() {
    let mut world = World::new();
    world.until("initial-render", |world| query_ready(&world.deck));
    let _ = world.take_seen();

    assert_eq!(
        world.deck.input(press(INPUT_KEY)),
        Ok(InputOutcome::Viewer {
            queued: 0,
            refused: 0
        }),
        "case=input-accepted"
    );
    let (method, payload, reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP}.{IID}.{QUERY}"),
        "case=wire-method"
    );
    assert_eq!(payload, b"request", "case=payload");

    // Render and input continue serially while the query call is pending.
    let focus = ShellInput::Chrome(ChromeInput::FocusPlacement {
        placement_id: "placement-1".to_owned(),
    });
    assert_eq!(
        world.deck.input(focus).expect("focus routes"),
        InputOutcome::Chrome,
        "case=focus"
    );
    world.step();
    assert_eq!(
        world.deck.input(press(INPUT_KEY)),
        Ok(InputOutcome::Viewer {
            queued: 0,
            refused: 0
        }),
        "case=input-during-pending-query"
    );
    world.until("render-while-query-pending", |world| {
        world.seen.contains(&Seen::Render)
    });
    let seen = world.take_seen();
    assert!(
        seen.contains(&Seen::Render),
        "case=render-during-pending-query seen={seen:?}"
    );
    assert!(
        world.worker.calls.try_recv().is_err(),
        "case=no-second-query-call-wh-67"
    );

    reply
        .send(Ok(b"page-bytes".to_vec()))
        .expect("worker answers");
    let want = Seen::QueryResult {
        method: QUERY.to_owned(),
        response: Some(b"page-bytes".to_vec()),
    };
    world.until("query-result-delivered", |world| world.seen.contains(&want));
    let seen = world.take_seen();
    let delivered = seen
        .iter()
        .position(|event| event == &want)
        .expect("query-result delivered");
    assert!(
        seen[delivered + 1..].contains(&Seen::Render),
        "case=render-after-query-result seen={seen:?}"
    );
}

#[test]
fn failed_query_call_delivers_none_response_and_clears_pending() {
    let mut world = World::new();
    world.until("initial-render", |world| query_ready(&world.deck));
    let _ = world.take_seen();
    world.deck.input(press(INPUT_KEY)).expect("input");
    let (_method, _payload, reply) = world.next_call();

    reply.send(Err(())).expect("worker resets call");
    let want = Seen::QueryResult {
        method: QUERY.to_owned(),
        response: None,
    };
    world.until("failed-query-delivered", |world| world.seen.contains(&want));
    let seen = world.take_seen();
    let delivered = seen
        .iter()
        .position(|event| event == &want)
        .expect("failed query result delivered");
    assert!(
        seen[delivered + 1..].contains(&Seen::Render),
        "case=render-after-failed-query-result seen={seen:?}"
    );

    // The viewer can queue the next query after delivery.
    world.deck.input(press(INPUT_KEY)).expect("next input");
    let (method, _payload, reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP}.{IID}.{QUERY}"),
        "case=next-method"
    );
    reply.send(Ok(b"next".to_vec())).expect("next answer");
    world.until("next-query-delivered", |world| {
        world.seen.iter().any(|event| {
            matches!(
                event,
                Seen::QueryResult {
                    response: Some(bytes),
                    ..
                } if bytes == b"next"
            )
        })
    });
}

#[test]
fn over_bound_query_response_delivers_none_and_keeps_viewer_usable() {
    let mut world = World::new();
    world.until("initial-render", |world| query_ready(&world.deck));
    let _ = world.take_seen();
    world.deck.input(press(INPUT_KEY)).expect("input");
    let (_method, _payload, reply) = world.next_call();

    reply
        .send(Ok(vec![0u8; MAX_QUERY_RESPONSE_BYTES + 1]))
        .expect("worker answers oversized bytes");
    let want = Seen::QueryResult {
        method: QUERY.to_owned(),
        response: None,
    };
    world.until("over-bound-query-delivered", |world| {
        world.seen.contains(&want)
    });
    let seen = world.take_seen();
    let delivered = seen
        .iter()
        .position(|event| event == &want)
        .expect("over-bound response delivered as None");
    assert!(
        seen[delivered + 1..].contains(&Seen::Render),
        "case=render-after-over-bound-result seen={seen:?}"
    );

    world.deck.input(press(INPUT_KEY)).expect("next input");
    let (method, _payload, reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP}.{IID}.{QUERY}"),
        "case=next-query-allowed"
    );
    reply.send(Ok(b"fresh".to_vec())).expect("fresh answer");
    world.until("fresh-query-delivered", |world| {
        world.seen.iter().any(|event| {
            matches!(
                event,
                Seen::QueryResult {
                    response: Some(bytes),
                    ..
                } if bytes == b"fresh"
            )
        })
    });
}

struct RecordingEffects {
    calls: std::sync::mpsc::SyncSender<EffectCall>,
}

impl EffectDispatcher for RecordingEffects {
    fn dispatch(&self, _origin: Option<&EffectOrigin>, effect: EffectCall) -> Result<(), String> {
        self.calls
            .try_send(effect)
            .expect("test effect receiver remains alive");
        Ok(())
    }
}

#[test]
fn deck_viewer_host_and_factory_are_exported_for_1_1_wiring() {
    let snapshot = SettingsSnapshot::from_defaults(&[])
        .expect("empty snapshot")
        .encode();
    let (calls_tx, calls) = sync_channel(4);
    let effects: Arc<dyn EffectDispatcher> = Arc::new(RecordingEffects { calls: calls_tx });
    assert!(
        DeckViewerHost::try_new(b"snapshot".to_vec(), effects.clone()).is_err(),
        "case=invalid-snapshot"
    );
    let mut host = DeckViewerHost::try_new(snapshot.clone(), effects).expect("valid snapshot");
    assert_eq!(
        ViewerHost::settings_snapshot(&mut host),
        snapshot,
        "case=host-snapshot"
    );
    let open = encode_string("https://example.com");
    assert_eq!(host.effect("open", &open), Ok(()), "case=host-effect");
    assert_eq!(
        calls.recv().expect("effect dispatched"),
        EffectCall::Open("https://example.com".to_owned()),
        "case=effect-call"
    );
    assert_eq!(host.query(QUERY, b"req"), Ok(()), "case=host-query");
}

#[test]
fn stale_query_does_not_block_new_viewer_query_or_deliver() {
    let mut world = World::new();
    world.until("initial-render", |world| query_ready(&world.deck));
    let _ = world.take_seen();
    world.deck.input(press(INPUT_KEY)).expect("input");
    let (_method, _payload, old_reply) = world.next_call();

    world.worker.set_state("boom");
    world.until("viewer-trapped", |world| {
        matches!(
            placement_content(&world.deck),
            PlacementContent::Unavailable { .. }
        )
    });
    world.worker.set_state("fresh");
    world.until("viewer-recreated", |world| query_ready(&world.deck));
    let _ = world.take_seen();

    // The old reply is still outstanding; the recreated viewer may query.
    world
        .deck
        .input(press(INPUT_KEY))
        .expect("input on new viewer");
    let (method, payload, new_reply) = world.next_call();
    assert_eq!(
        method,
        format!("app.{APP}.{IID}.{QUERY}"),
        "case=new-query-method"
    );
    assert_eq!(payload, b"request", "case=new-query-payload");
    new_reply.send(Ok(b"fresh".to_vec())).expect("new reply");
    let fresh = Seen::QueryResult {
        method: QUERY.to_owned(),
        response: Some(b"fresh".to_vec()),
    };
    world.until("fresh-query-delivered", |world| world.seen.contains(&fresh));
    let seen = world.take_seen();
    let delivered = seen
        .iter()
        .position(|event| event == &fresh)
        .expect("fresh result delivered");
    assert!(
        seen[delivered + 1..].contains(&Seen::Render),
        "case=render-after-fresh-result seen={seen:?}"
    );

    old_reply
        .send(Ok(b"stale".to_vec()))
        .expect("old reply arrives");
    for _ in 0..100 {
        world.step();
    }
    let seen = world.take_seen();
    assert!(
        !seen.iter().any(|event| matches!(
            event,
            Seen::QueryResult {
                response: Some(bytes),
                ..
            } if bytes == b"stale"
        )),
        "case=stale-reply-dropped seen={seen:?}"
    );
    assert!(query_ready(&world.deck), "case=new-viewer-stays-ready");
}
