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
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use bytes::Bytes;
use common::{
    DEMO_SCHEMA, Deck, IID, Task, demo_package, engine_compile, iid, memory_pair, no_deadline,
    notice_of, placement_content, poll_tasks, press, run_until, session_with, shown_count,
    shown_note, sources, submit, viewer_packages,
};
use lattice_app_host::{AppHost, AppPackage};
use lattice_app_package::{
    GetRequest, GetResponse, InstanceMode, InventoryRequest, InventoryResponse, METHOD_GET,
    METHOD_INVENTORY, Manifest, PKG_FETCH_DEADLINE, Package, PackageId, PkgError, Runner,
    decode_canonical, encode_canonical,
};
use lattice_app_service::AppService;
use lattice_deck_model::PlacementContent;
use lattice_deck_session::{
    CompileViewer, DeckPackages, FetchTimer, SendViewerFactory, ViewerPackages,
};
use lattice_demo_common::{KEY_INCREMENT, KEY_NOTE_INPUT};
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, PACKAGE_BYTES, RUNNER_COMPONENT, SCHEMA_VERSION,
    VIEWER_COMPONENT, demo_registry,
};
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream};
use lattice_rpc::{INTENT_CHANNEL_ID, Incoming, MethodRouter, RpcConn, RpcError};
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
    incoming_tx: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
    /// Methods of accepted calls outside the `pkg` namespace.
    seen: Vec<String>,
    /// Package ids of every `pkg.get` call.
    gets: mpsc::Receiver<String>,
    /// Package lists of every `pkg.inventory` offer.
    offers: mpsc::Receiver<Vec<String>>,
    /// Calls toward the deck, as PP-45 pulls make them.
    to_deck: RpcConn<MemoryConn>,
    tasks: Vec<Task>,
}

impl Worker {
    fn new(rpc: RpcConn<MemoryConn>, serve: Serve, package_id: &str) -> Self {
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
        let mut host = AppHost::new().expect("host");
        host.register_package(AppPackage {
            app_id: APP_ID.to_owned(),
            package_id: package_id.to_owned(),
            schema_version: SCHEMA_VERSION,
            registry: demo_registry,
            runner_factory: Arc::new(runner),
            process_using: false,
            queries: Vec::new(),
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
        let to_deck = RpcConn::new(rpc.conn().clone());
        let accept = accept_into(rpc, incoming_tx.clone());
        Self {
            service,
            methods: Rc::new(methods),
            incoming,
            incoming_tx,
            seen: Vec::new(),
            gets,
            offers,
            to_deck,
            tasks: vec![accept],
        }
    }

    /// Serves a new deck connection with the same service and state.
    fn attach(&mut self, rpc: RpcConn<MemoryConn>) {
        self.to_deck = RpcConn::new(rpc.conn().clone());
        self.tasks.push(accept_into(rpc, self.incoming_tx.clone()));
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
                Incoming::Channel(channel) if channel.channel_id() == INTENT_CHANNEL_ID => {
                    let served = self.service.accept_intents(channel);
                    self.tasks.push(Box::pin(async move {
                        drop(served.await);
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

/// Forwards every accepted call and channel of `rpc` into `sink`.
fn accept_into(
    rpc: RpcConn<MemoryConn>,
    sink: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
) -> Task {
    Box::pin(async move {
        while let Ok(next) = rpc.accept().await {
            if sink.send(next).await.is_err() {
                return;
            }
        }
    })
}

struct World {
    deck: Deck,
    deck_rpc: RpcConn<MemoryConn>,
    /// The deck host's router for calls the worker opens: `pkg.get`.
    deck_methods: Rc<MethodRouter<MemorySendStream>>,
    deck_incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    deck_incoming_tx: mpsc::Sender<Incoming<MemorySendStream, MemoryRecvStream>>,
    deck_tasks: Vec<Task>,
    worker: Worker,
}

impl World {
    /// A deck embedding the demo package, which its host serves (PP-74).
    fn new() -> Self {
        Self::embedding(engine_compile())
    }

    /// A deck embedding the demo package that compiles with `compile`.
    fn embedding(compile: CompileViewer) -> Self {
        let mut viewers = sources(compile, no_deadline(), &[demo_package()]);
        viewers.register_schema(APP_ID, DEMO_SCHEMA);
        let embedded = DeckPackages::new([&demo_package()]);
        let serve = Serve::Bytes(PACKAGE_BYTES.to_vec());
        Self::wire(viewers, &embedded, serve, CANONICAL_PACKAGE_ID)
    }

    /// A deck over `viewers` and a worker answering `pkg.get` with `serve`.
    fn connect(viewers: ViewerPackages, serve: Serve) -> Self {
        Self::wire(viewers, &DeckPackages::new([]), serve, CANONICAL_PACKAGE_ID)
    }

    /// A deck over `viewers` whose host serves `embedded`, and a worker
    /// projecting `package_id` that answers `pkg.get` with `serve`.
    fn wire(
        viewers: ViewerPackages,
        embedded: &DeckPackages,
        serve: Serve,
        package_id: &str,
    ) -> Self {
        let (deck_rpc, worker_rpc) = memory_pair();
        let probe = RpcConn::new(deck_rpc.conn().clone());
        let mut methods = MethodRouter::new();
        embedded.register(&mut methods);
        let accepting = RpcConn::new(deck_rpc.conn().clone());
        let (deck_incoming_tx, deck_incoming) = mpsc::channel(16);
        let accept = accept_into(accepting, deck_incoming_tx.clone());
        Self {
            deck: session_with(deck_rpc, viewers),
            deck_rpc: probe,
            deck_methods: Rc::new(methods),
            deck_incoming,
            deck_incoming_tx,
            deck_tasks: vec![accept],
            worker: Worker::new(worker_rpc, serve, package_id),
        }
    }

    /// Closes the connection and rebinds the deck on a new one to the same
    /// worker, as an RL-15 re-dial delivers it (RC rebuild steps).
    fn reconnect(&mut self) {
        self.deck_rpc.close(CloseReason::Done);
        self.rebind();
    }

    /// Rebinds the deck on a new connection to the same worker.
    fn rebind(&mut self) {
        let (deck_rpc, worker_rpc) = memory_pair();
        self.worker.attach(worker_rpc);
        let accepting = RpcConn::new(deck_rpc.conn().clone());
        self.deck_tasks
            .push(accept_into(accepting, self.deck_incoming_tx.clone()));
        self.deck_rpc = RpcConn::new(deck_rpc.conn().clone());
        self.deck.rebind(deck_rpc);
    }

    /// One `pkg.get` the worker sends to the deck (PP-45).
    fn worker_pulls(&mut self, id: &str) -> GetResponse {
        let (tx, mut rx) = oneshot::channel();
        let rpc = RpcConn::new(self.worker.to_deck.conn().clone());
        let request = encode_canonical(&GetRequest { id: id.to_owned() });
        self.worker.tasks.push(Box::pin(async move {
            drop(tx.send(rpc.unary_call_bytes(METHOD_GET, &request).await));
        }));
        let mut answer = None;
        run_until("worker-pull", || {
            self.step();
            answer = rx.try_recv().ok();
            answer.is_some()
        });
        let bytes = answer.expect("answered").expect("served");
        decode_canonical(&bytes).expect("canonical answer")
    }

    /// Accepts the calls the worker opens toward the deck.
    fn accept_deck_calls(&mut self) {
        while let Ok(next) = self.deck_incoming.try_recv() {
            let Incoming::Call(call) = next else {
                panic!("the worker opens calls only");
            };
            let methods = Rc::clone(&self.deck_methods);
            self.deck_tasks.push(Box::pin(async move {
                drop(methods.dispatch(call).await);
            }));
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
        self.accept_deck_calls();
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
    // WH-103: viewer intents travel on the intent channel, not as calls.
    assert!(world.worker.seen.is_empty(), "case=no-one-shot-intent");
    assert_eq!(world.worker.tip(), Some(1), "case=one-commit");

    world
        .deck
        .input(submit(KEY_NOTE_INPUT, "hello"))
        .expect("submit");
    world.until("note", |world| {
        shown_note(&world.deck).as_deref() == Some("Note: hello")
    });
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
// RC-11: shown state survives the rebind; RC step 2 re-offers the embedded
// package; an intent round-trips over the new connection.
#[test]
fn a_rebind_keeps_shown_state_and_round_trips_on_the_new_connection() {
    let mut world = World::new();
    world.until("first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    world.until("count-1", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 1")
    });
    assert_eq!(world.offers().len(), 1, "case=first-offer");

    world.reconnect();
    assert_eq!(
        shown_count(&world.deck).as_deref(),
        Some("Count: 1"),
        "case=kept-until-confirmed"
    );
    world.deck.input(press(KEY_INCREMENT)).expect("press again");
    world.until("count-2", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 2")
    });
    assert_eq!(world.offers().len(), 1, "case=re-offered");
    assert_eq!(world.worker.tip(), Some(2), "case=two-commits");
}

// RC-8, RC-11: a deck that pumped through the outage keeps its retained
// state replica, so input right after the rebind reaches the viewer and its
// intent round-trips on the new connection.
#[test]
fn input_right_after_a_rebind_that_followed_an_outage_is_delivered() {
    let mut world = World::new();
    world.until("first-frame", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    world.deck.input(press(KEY_INCREMENT)).expect("press");
    world.until("count-1", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 1")
    });

    world.deck_rpc.close(CloseReason::Done);
    world.settle();
    world.rebind();
    world
        .deck
        .input(press(KEY_INCREMENT))
        .expect("press after rebind");
    world.until("count-2", |world| {
        shown_count(&world.deck).as_deref() == Some("Count: 2")
    });
}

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

#[test]
fn the_worker_pulls_an_offered_package_from_the_deck_pp_74_pp_75() {
    let mut world = World::new();
    world.until("offered", |world| shown_count(&world.deck).is_some());
    assert_eq!(
        world.offers(),
        [vec![CANONICAL_PACKAGE_ID.to_owned()]],
        "case=offer"
    );
    let GetResponse::Ok(bytes) = world.worker_pulls(CANONICAL_PACKAGE_ID) else {
        panic!("case=pp-74-served");
    };
    assert_eq!(bytes, PACKAGE_BYTES, "case=canonical-bytes");
    let other = PackageId::of_bytes(b"not embedded").to_string();
    assert_eq!(
        world.worker_pulls(&other),
        GetResponse::Error(PkgError::UnknownPackage),
        "case=pp-75"
    );
}

#[test]
fn pump_never_compiles_a_viewer_inline_pp_76() {
    let (compiled_tx, compiled) = sync_channel::<()>(8);
    let inner = engine_compile();
    let compile: CompileViewer = Arc::new(
        move |module: &[u8],
              manifest: &Manifest,
              built_in_trusted: bool|
              -> Option<SendViewerFactory> {
            compiled_tx.try_send(()).expect("compile reports");
            inner(module, manifest, built_in_trusted)
        },
    );
    let mut world = World::embedding(compile);
    let mut total = 0;
    run_until("compiled-first-frame", || {
        world.worker.step();
        world.accept_deck_calls();
        for task in world.deck.take_tasks() {
            world.deck_tasks.push(task);
        }
        poll_tasks(&mut world.deck_tasks);
        total += compiled.try_iter().count();
        world.deck.pump();
        assert_eq!(compiled.try_iter().count(), 0, "case=no-compile-in-pump");
        shown_count(&world.deck).as_deref() == Some("Count: 0")
    });
    assert_eq!(total, 1, "case=compiled-once");
}

#[test]
fn a_fetched_package_of_another_app_is_never_cached_pp_70() {
    let manifest = Manifest::try_new(
        "dev.lattice.other".to_owned(),
        "0.1.0",
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::None,
        Vec::new(),
    )
    .expect("valid manifest");
    let other = Package::try_new(manifest, None, VIEWER_COMPONENT.to_vec()).expect("package");
    let id = other.id();
    let serve = Serve::Bytes(other.encode());
    let viewers = schema_only(no_deadline());
    let mut world = World::wire(viewers, &DeckPackages::new([]), serve, &id.to_string());
    world.until("pp-59-placeholder", unavailable);
    world.settle();
    assert!(!world.deck.viewers().is_cached(&id), "case=pp-70-uncached");
    assert_eq!(world.gets(), [id.to_string()], "case=one-fetch");
}
