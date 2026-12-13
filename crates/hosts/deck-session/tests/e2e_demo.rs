//! In-process end to end: the worker app service with the real demo runner
//! and the deck session with the real demo viewer, over one
//! `lattice-reliable-memory` connection. Deterministic and bounded.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::rc::Rc;
use std::sync::Arc;

use common::{
    IID, Task, demo_session, iid, memory_pair, notice_of, poll_tasks, press, run_until,
    shown_count, shown_note, submit,
};
use lattice_app_host::{AppHost, AppPackage};
use lattice_app_service::AppService;
use lattice_deck_session::DeckSession;
use lattice_demo_common::{KEY_INCREMENT, KEY_NOTE_INPUT};
use lattice_demo_package::{APP_ID, PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::instance_state_stream_name;
use tokio::sync::{mpsc, oneshot};

/// Worker side: the app service plus the methods of every accepted call.
struct Worker {
    service: AppService,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    seen: Vec<String>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>) -> Self {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
        let mut host = AppHost::new().expect("host");
        host.register_package(AppPackage {
            app_id: APP_ID.to_owned(),
            package_id: PACKAGE_ID.to_owned(),
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
            runner_factory: Arc::new(runner),
        })
        .expect("package");
        // Temporary singleton iid (ROADMAP R4); R5 allocates it.
        host.start_instance(APP_ID, iid(), 1).expect("start");
        let service = AppService::new(host);
        let mut methods = MethodRouter::new();
        service.register(&mut methods);
        let (incoming_tx, incoming) = mpsc::channel(16);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            service,
            methods: Rc::new(methods),
            incoming,
            seen: Vec::new(),
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    self.seen.push(call.method().to_owned());
                    let methods = Rc::clone(&self.methods);
                    self.tasks.push(Box::pin(async move {
                        drop(methods.dispatch(call).await);
                    }));
                }
                Incoming::Channel(channel) => {
                    let driver = self.service.accept_sync(channel).expect("sync channel");
                    self.tasks.push(Box::pin(async move {
                        drop(driver.serve().await);
                    }));
                }
            }
        }
        self.service.pump().expect("service pump");
    }

    fn tip(&self) -> Option<u64> {
        self.service
            .host()
            .owner()
            .tip(&instance_state_stream_name(&iid()))
    }
}

struct World {
    deck: DeckSession<MemoryConn>,
    deck_rpc: RpcConn<MemoryConn>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    fn new() -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        Self {
            deck: demo_session(deck_rpc),
            deck_rpc: probe,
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

    /// A raw intent call outside the viewer, as a misbehaving caller would.
    fn raw_call(&mut self, action: &str, payload: &[u8]) -> IntentResult {
        let (tx, mut rx) = oneshot::channel();
        let rpc = RpcConn::new(self.deck_rpc.conn().clone());
        let method = format!("app.{APP_ID}.{IID}.{action}");
        let payload = payload.to_vec();
        self.deck_tasks.push(Box::pin(async move {
            drop(tx.send(rpc.unary_call_bytes(&method, &payload).await));
        }));
        let mut answer = None;
        run_until("raw-call", || {
            self.step();
            answer = rx.try_recv().ok();
            answer.is_some()
        });
        let bytes = answer.expect("answered").expect("served");
        decode_intent_result(&bytes).expect("canonical")
    }
}

#[test]
fn demo_round_trips_from_deck_press_to_worker_commit_and_back() {
    let mut world = World::new();
    world.until("first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });

    world.deck.input(press(KEY_INCREMENT)).expect("press");
    world.until("count-1", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 1")
    });
    let increment = format!("app.dev.lattice.demo.{IID}.increment");
    assert_eq!(world.worker.seen, [increment], "case=rpc-method");
    assert_eq!(world.worker.tip(), Some(1), "case=one-commit");

    world
        .deck
        .input(submit(KEY_NOTE_INPUT, "hello"))
        .expect("submit");
    world.until("note", |world| {
        shown_note(&world.deck).as_deref() == Some("Note: hello")
    });
    assert_eq!(
        world.worker.seen.last().map(String::as_str),
        Some(format!("app.dev.lattice.demo.{IID}.set_note").as_str()),
        "case=set-note-method"
    );
    assert_eq!(world.worker.tip(), Some(2), "case=two-commits");

    let result = world.raw_call("increment", &[1]);
    assert!(
        matches!(result, IntentResult::Error(_)),
        "case=app-error got={result:?}"
    );
    for _ in 0..200 {
        world.step();
    }
    assert_eq!(world.worker.tip(), Some(2), "case=no-commit");
    assert_eq!(
        shown_count(&world.deck).as_deref(),
        Some("Count: 1"),
        "case=count-kept"
    );
    assert_eq!(
        shown_note(&world.deck).as_deref(),
        Some("Note: hello"),
        "case=note-kept"
    );
    assert!(notice_of(&world.deck).is_none(), "case=deck-intents-clean");
}
