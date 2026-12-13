//! In-process end to end: the worker app service with the real demo runner
//! and the deck session with the real demo viewer, over one
//! `lattice-reliable-memory` connection. Deterministic and bounded.
//!
//! The worker projects the demo's canonical package id and answers `pkg.get`
//! and `pkg.inventory`, so the deck either embeds the viewer (PP-22) or
//! fetches it by hash (PP-23, PP-49, `docs/specs/app_sdk/12-package-viewer.md`).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic test harness failures are test failures"
)]

mod common;

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use common::{
    DEMO_SCHEMA, IID, Task, demo_session, iid, memory_pair, no_deadline, notice_of,
    placement_content, poll_tasks, press, run_until, session_with, shown_count, shown_note, submit,
    viewer_packages,
};
use lattice_app_host::{AppHost, AppPackage};
use lattice_app_package::{
    GetRequest, GetResponse, InventoryRequest, InventoryResponse, METHOD_GET, METHOD_INVENTORY,
    PKG_FETCH_DEADLINE, PackageId, decode_canonical, encode_canonical,
};
use lattice_app_service::AppService;
use lattice_deck_model::PlacementContent;
use lattice_deck_session::{DeckSession, FetchTimer, ViewerPackages};
use lattice_demo_common::{KEY_INCREMENT, KEY_NOTE_INPUT};
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::instance_state_stream_name;
use tokio::sync::{mpsc, oneshot, watch};

/// How the worker answers `pkg.get`.
#[derive(Clone)]
enum Serve {
    /// These bytes, whatever id is asked.
    Bytes(Vec<u8>),
    /// Never answers.
    Silent,
}

/// Worker side: the app service plus the methods of every accepted call.
struct Worker {
    service: AppService,
    methods: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    /// Methods of accepted calls outside the `pkg` namespace.
    seen: Vec<String>,
    /// Package ids of every `pkg.get` call.
    gets: mpsc::Receiver<String>,
    /// Package lists of every `pkg.inventory` offer.
    offers: mpsc::Receiver<Vec<String>>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, serve: Serve) -> Self {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
        let mut host = AppHost::new().expect("host");
        host.register_package(AppPackage {
            app_id: APP_ID.to_owned(),
            package_id: CANONICAL_PACKAGE_ID.to_owned(),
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
        let (gets_tx, gets) = mpsc::channel(16);
        methods.register_unary(METHOD_GET, move |payload: Bytes| {
            let request: GetRequest = decode_canonical(&payload).expect("canonical get");
            gets_tx.try_send(request.id).expect("gets queue");
            let serve = serve.clone();
            async move {
                let Serve::Bytes(bytes) = serve else {
                    return std::future::pending().await;
                };
                Ok::<_, RpcError>(Bytes::from(encode_canonical(&GetResponse::Ok(bytes))))
            }
        });
        let (offers_tx, offers) = mpsc::channel(16);
        methods.register_unary(METHOD_INVENTORY, move |payload: Bytes| {
            let request: InventoryRequest = decode_canonical(&payload).expect("canonical offer");
            offers_tx.try_send(request.packages).expect("offers queue");
            async { Ok(Bytes::from(encode_canonical(&InventoryResponse::Ok))) }
        });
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
            gets,
            offers,
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    if !call.method().starts_with("pkg.") {
                        self.seen.push(call.method().to_owned());
                    }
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
    /// A deck embedding the demo package.
    fn new() -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        Self {
            deck: demo_session(deck_rpc),
            deck_rpc: probe,
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, Serve::Bytes(PACKAGE_BYTES.to_vec())),
        }
    }

    /// A deck over `viewers` and a worker answering `pkg.get` with `serve`.
    fn connect(viewers: ViewerPackages, serve: Serve) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        Self {
            deck: session_with(deck_rpc, viewers),
            deck_rpc: probe,
            deck_tasks: Vec::new(),
            worker: Worker::new(worker_rpc, serve),
        }
    }

    fn settle(&mut self) {
        for _ in 0..200 {
            self.step();
        }
    }

    /// Package ids requested through `pkg.get` since the last call.
    fn gets(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.worker.gets.try_recv().ok()).collect()
    }

    /// `pkg.inventory` offers received since the last call.
    fn offers(&mut self) -> Vec<Vec<String>> {
        std::iter::from_fn(|| self.worker.offers.try_recv().ok()).collect()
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

/// Viewer sources that know the demo state schema but hold no package.
fn schema_only(timer: FetchTimer) -> ViewerPackages {
    let mut viewers = viewer_packages(timer);
    viewers.register_schema(APP_ID, DEMO_SCHEMA);
    viewers
}

fn demo_id() -> PackageId {
    PackageId::parse(CANONICAL_PACKAGE_ID).expect("committed id")
}

fn unavailable(world: &World) -> bool {
    matches!(
        placement_content(&world.deck),
        PlacementContent::Unavailable { .. }
    )
}

#[test]
fn embedded_viewer_is_offered_and_never_fetched_pp_22_pp_58() {
    let mut world = World::new();
    world.until("first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    world.settle();
    assert_eq!(world.gets(), Vec::<String>::new(), "case=no-fetch");
    assert_eq!(
        world.offers(),
        [vec![CANONICAL_PACKAGE_ID.to_owned()]],
        "case=offer"
    );
    assert!(
        !world.deck.viewers().is_cached(&demo_id()),
        "case=embedded-not-cached"
    );
}

#[test]
fn first_connect_fetches_the_viewer_and_the_second_fetches_none() {
    let mut world = World::connect(
        schema_only(no_deadline()),
        Serve::Bytes(PACKAGE_BYTES.to_vec()),
    );
    world.until("fetched-first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    world.until("fetched-count-1", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 1")
    });
    world.settle();
    assert_eq!(world.gets(), [CANONICAL_PACKAGE_ID], "case=pp-49-one-fetch");
    assert!(
        world.deck.viewers().is_cached(&demo_id()),
        "case=pp-63-cached"
    );
    // PP-24, PP-58: the fetched package is never offered, so never desired.
    assert_eq!(world.offers(), [Vec::<String>::new()], "case=first-offer");

    let viewers = world.deck.into_viewers();
    let mut again = World::connect(viewers, Serve::Bytes(PACKAGE_BYTES.to_vec()));
    again.until("cached-first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    again.settle();
    assert_eq!(again.gets(), Vec::<String>::new(), "case=pp-65-no-fetch");
    assert_eq!(again.offers(), [Vec::<String>::new()], "case=second-offer");
}

#[test]
fn corrupt_package_bytes_render_the_placeholder_and_stay_uncached() {
    let mut corrupt = PACKAGE_BYTES.to_vec();
    let last = corrupt.last_mut().expect("nonempty package");
    *last ^= 0xff;
    let mut world = World::connect(schema_only(no_deadline()), Serve::Bytes(corrupt));
    world.until("pp-48-placeholder", unavailable);
    world.settle();
    assert!(unavailable(&world), "case=placeholder-kept");
    assert!(!world.deck.is_attached(&iid()), "case=no-bridge");
    assert!(
        !world.deck.viewers().is_cached(&demo_id()),
        "case=pp-64-uncached"
    );
    assert_eq!(world.gets(), [CANONICAL_PACKAGE_ID], "case=pp-69-no-retry");
}

#[test]
fn unanswered_fetch_fails_at_the_deadline() {
    let (fire, fired) = watch::channel(false);
    let (asked_tx, mut asked) = mpsc::channel::<Duration>(4);
    let timer: FetchTimer = Box::new(move |duration| {
        asked_tx.try_send(duration).expect("timer queue");
        let mut fired = fired.clone();
        Box::pin(async move {
            // A closed sender never fires the deadline.
            if fired.wait_for(|fired| *fired).await.is_err() {
                std::future::pending::<()>().await;
            }
        })
    });
    let mut world = World::connect(schema_only(timer), Serve::Silent);
    let mut gets = Vec::new();
    run_until("fetch-sent", || {
        world.step();
        gets.extend(world.gets());
        !gets.is_empty()
    });
    world.settle();
    assert_eq!(gets, [CANONICAL_PACKAGE_ID], "case=fetch-sent");
    assert_eq!(
        asked.try_recv().ok(),
        Some(PKG_FETCH_DEADLINE),
        "case=pp-68-bound"
    );
    assert_eq!(
        placement_content(&world.deck),
        PlacementContent::Empty,
        "case=pp-62-pending"
    );
    fire.send(true).expect("fire");
    world.until("pp-68-placeholder", unavailable);
}
