//! In-process end to end: a small fake deck offering built-in packages and
//! a worker provisioning its durable cache, over one `lattice-reliable-memory`
//! connection. The real deck side lives in `lattice-deck-session`. One thread polls every future with a no-op waker; every wait
//! is bounded.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use bytes::Bytes;
use lattice_app_package::{
    GetRequest, GetResponse, InstanceMode, InventoryRequest, InventoryResponse, METHOD_GET,
    METHOD_INVENTORY, Manifest, PKG_FETCH_DEADLINE, Package, PackageError, PackageId, PkgError,
    Runner, decode_canonical, encode_canonical,
};
use lattice_link_contract::NodeId;
use lattice_package_cache::{CacheError, FsStore, Installed, PackageCache};
use lattice_package_service::{Fetch, FetchError, FetchOutcome, PackageService, WorkerPackages};
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use tokio::sync::{mpsc, oneshot};

const MAX_STEPS: usize = 5_000;
/// Rounds a quiet world keeps stepping to prove nothing more happens.
const QUIET_STEPS: usize = 300;

type Task = Pin<Box<dyn Future<Output = ()>>>;
type Router = MethodRouter<MemorySendStream>;

fn deck_id() -> NodeId {
    NodeId::from_bytes([1; 32])
}

fn worker_id() -> NodeId {
    NodeId::from_bytes([2; 32])
}

fn package(n: usize) -> Package {
    let manifest = Manifest::try_new(
        "dev.lattice.fixture".to_owned(),
        &format!("0.{n}.0"),
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("valid manifest");
    Package::try_new(manifest, Some(b"runner".to_vec()), n.to_le_bytes().to_vec())
        .expect("valid package")
}

/// Fake deck: built-in packages it offers and serves through `pkg.get`.
#[derive(Clone)]
struct DeckPackages {
    packages: Arc<BTreeMap<PackageId, Vec<u8>>>,
}

impl DeckPackages {
    fn new<'a>(packages: impl IntoIterator<Item = &'a Package>) -> Self {
        let packages = packages
            .into_iter()
            .map(|package| (package.id(), package.encode()))
            .collect();
        Self {
            packages: Arc::new(packages),
        }
    }

    fn ids(&self) -> Vec<PackageId> {
        self.packages.keys().copied().collect()
    }

    fn get(&self, request: &GetRequest) -> GetResponse {
        let id = match request.validate() {
            Ok(id) => id,
            Err(error) => return GetResponse::Error(error),
        };
        self.packages
            .get(&id)
            .map_or(GetResponse::Error(PkgError::UnknownPackage), |bytes| {
                GetResponse::Ok(bytes.clone())
            })
    }

    fn register(&self, router: &mut Router) {
        let packages = self.clone();
        router.register_unary(METHOD_GET, move |payload: Bytes| {
            let request: GetRequest = decode_canonical(&payload).expect("canonical request");
            let response = packages.get(&request);
            async move { Ok(Bytes::from(encode_canonical(&response))) }
        });
    }
}

/// The deck's `pkg.inventory` call.
async fn offer_inventory(
    rpc: &RpcConn<MemoryConn>,
    request: &InventoryRequest,
) -> Result<(), FetchError> {
    let bytes = rpc
        .unary_call_bytes(METHOD_INVENTORY, &encode_canonical(request))
        .await?;
    match decode_canonical(&bytes)? {
        InventoryResponse::Ok => Ok(()),
        InventoryResponse::Error(error) => Err(FetchError::Rejected(error)),
    }
}

/// The deck's viewer fetch: `pkg.get`, then PKR-12 verification.
async fn fetch_verified(rpc: &RpcConn<MemoryConn>, id: &PackageId) -> Result<Package, FetchError> {
    let bytes = rpc
        .unary_call_bytes(METHOD_GET, &encode_canonical(&GetRequest::of(id)))
        .await?;
    match decode_canonical(&bytes)? {
        GetResponse::Ok(package) => Ok(Package::decode_verified(&package, id)?),
        GetResponse::Error(error) => Err(FetchError::Rejected(error)),
    }
}

fn poll_tasks(tasks: &mut Vec<Task>) {
    let mut cx = Context::from_waker(Waker::noop());
    tasks.retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
}

/// One side of the connection: an accept loop and its method router.
struct Side {
    router: Rc<Router>,
    incoming: mpsc::Receiver<Incoming<MemorySendStream, MemoryRecvStream>>,
    seen: Vec<String>,
    tasks: Vec<Task>,
}

impl Side {
    fn new(conn: MemoryConn, router: Router) -> Self {
        let rpc = RpcConn::new(conn);
        let (sender, incoming) = mpsc::channel(16);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = rpc.accept().await {
                if sender.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            router: Rc::new(router),
            incoming,
            seen: Vec::new(),
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        poll_tasks(&mut self.tasks);
        while let Ok(next) = self.incoming.try_recv() {
            let Incoming::Call(call) = next else {
                panic!("pkg uses calls only");
            };
            self.seen.push(call.method().to_owned());
            let router = Rc::clone(&self.router);
            self.tasks.push(Box::pin(async move {
                drop(router.dispatch(call).await);
            }));
        }
    }

    fn calls(&self, method: &str) -> usize {
        self.seen.iter().filter(|seen| *seen == method).count()
    }
}

/// A deck and a worker over one memory connection.
struct World {
    deck: Side,
    deck_conn: MemoryConn,
    worker: Side,
    worker_conn: MemoryConn,
    service: PackageService<FsStore>,
    hold: bool,
    held: Vec<Fetch>,
    outcomes: Vec<(PackageId, FetchOutcome)>,
    /// The injected clock; tests advance it explicitly.
    now: Instant,
}

impl World {
    fn new(deck_router: Router, cache: &Path) -> Self {
        let (deck_conn, worker_conn) = conn_pair(deck_id(), worker_id()).expect("pair");
        let (cache, _) = PackageCache::open(FsStore::open(cache).expect("store")).expect("cache");
        let service = PackageService::new(WorkerPackages::new(cache));
        let mut worker_router = Router::new();
        service.register(&mut worker_router, deck_id());
        Self {
            deck: Side::new(deck_conn.clone(), deck_router),
            deck_conn,
            worker: Side::new(worker_conn.clone(), worker_router),
            worker_conn,
            service,
            hold: false,
            held: Vec::new(),
            outcomes: Vec::new(),
            now: Instant::now(),
        }
    }

    fn serving(packages: &DeckPackages, cache: &Path) -> Self {
        let mut router = Router::new();
        packages.register(&mut router);
        Self::new(router, cache)
    }

    fn step(&mut self) {
        self.deck.step();
        self.worker.step();
        let pump = self.service.pump(self.now);
        self.outcomes.extend(pump.outcomes);
        if let Some(fetch) = pump.fetch {
            assert_eq!(fetch.source(), deck_id(), "case=fetch-source");
            if self.hold {
                self.held.push(fetch);
            } else {
                self.start(fetch);
            }
        }
    }

    fn start(&mut self, fetch: Fetch) {
        let rpc = RpcConn::new(self.worker_conn.clone());
        let task = self.service.fetch_task(rpc, fetch);
        self.worker.tasks.push(Box::pin(task));
    }

    fn until(&mut self, case: &str, mut done: impl FnMut(&Self) -> bool) {
        for _ in 0..MAX_STEPS {
            self.step();
            if done(self) {
                return;
            }
        }
        panic!("case={case} timed out");
    }

    fn quiet(&mut self) {
        for _ in 0..QUIET_STEPS {
            self.step();
        }
    }

    /// Runs one deck-side call to completion.
    fn deck_call<T: 'static>(
        &mut self,
        call: impl FnOnce(RpcConn<MemoryConn>) -> Pin<Box<dyn Future<Output = T>>>,
    ) -> T {
        let (sender, mut answer) = oneshot::channel();
        let future = call(RpcConn::new(self.deck_conn.clone()));
        self.deck.tasks.push(Box::pin(async move {
            drop(sender.send(future.await));
        }));
        let mut got = None;
        for _ in 0..MAX_STEPS {
            self.step();
            if let Ok(value) = answer.try_recv() {
                got = Some(value);
                break;
            }
        }
        got.expect("deck call answered")
    }

    fn offer(&mut self, ids: &[PackageId]) -> Result<(), FetchError> {
        let request = InventoryRequest::of(ids);
        self.deck_call(move |rpc| Box::pin(async move { offer_inventory(&rpc, &request).await }))
    }

    fn viewer_fetch(&mut self, id: PackageId) -> Result<Package, FetchError> {
        self.deck_call(move |rpc| Box::pin(async move { fetch_verified(&rpc, &id).await }))
    }

    fn cached(&self) -> BTreeSet<PackageId> {
        self.service
            .core()
            .cache()
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }
}

fn dir_entries(path: &Path) -> BTreeSet<String> {
    std::fs::read_dir(path)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .into_string()
                .expect("utf-8")
        })
        .collect()
}

// PP-13 with PP-9: the second connect, after a worker restart, transfers
// zero package bytes because every offered package is cached.
#[test]
fn second_connect_transfers_zero_package_bytes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let built_in = [package(1), package(2)];
    let deck = DeckPackages::new(&built_in);
    let want: BTreeSet<PackageId> = deck.ids().into_iter().collect();

    let mut first = World::serving(&deck, dir.path());
    first.offer(&deck.ids()).expect("first offer");
    first.until("first-provision", |world| world.cached() == want);
    assert_eq!(
        first.deck.calls(METHOD_GET),
        2,
        "case=first-connect-fetches"
    );
    drop(first);

    let mut second = World::serving(&deck, dir.path());
    assert_eq!(second.cached(), want, "case=restart-keeps-cache");
    second.offer(&deck.ids()).expect("second offer");
    second.quiet();
    assert_eq!(second.deck.calls(METHOD_GET), 0, "case=zero-package-calls");
    assert_eq!(second.worker.calls(METHOD_INVENTORY), 1, "case=offered");
}

// PP-14: bytes that fail the content hash never enter the cache.
#[test]
fn corrupt_package_bytes_are_refused_and_the_cache_is_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (good, bad) = (package(1), package(2));
    let deck = DeckPackages::new([&good, &bad]);
    let (good_id, bad_id) = (good.id(), bad.id());

    let mut router = Router::new();
    let honest = deck.clone();
    router.register_unary(METHOD_GET, move |payload: Bytes| {
        let request: GetRequest = decode_canonical(&payload).expect("canonical request");
        let mut response = honest.get(&request);
        if request.validate() == Ok(bad_id)
            && let GetResponse::Ok(bytes) = &mut response
        {
            let last = bytes.len() - 1;
            bytes[last] ^= 1;
        }
        async move { Ok(Bytes::from(encode_canonical(&response))) }
    });
    let mut world = World::new(router, dir.path());
    world.offer(&[good_id]).expect("seed offer");
    world.until("seed", |world| world.cached().len() == 1);
    let before = dir_entries(dir.path());

    world.offer(&[good_id, bad_id]).expect("offer");
    world.until("refused", |world| {
        world.outcomes.iter().any(|(id, _)| *id == bad_id)
    });
    world.quiet();
    let (_, outcome) = world
        .outcomes
        .iter()
        .find(|(id, _)| *id == bad_id)
        .expect("outcome");
    assert!(
        matches!(
            outcome,
            FetchOutcome::Refused(CacheError::Invalid(PackageError::HashMismatch))
        ),
        "case=refused got={outcome:?}"
    );
    assert_eq!(world.cached(), BTreeSet::from([good_id]), "case=index");
    assert_eq!(dir_entries(dir.path()), before, "case=store");
}

// PP-44 with PP-45: the latest inventory wins; bytes of a package it
// dropped are discarded, and only its own missing packages are fetched.
#[test]
fn the_latest_inventory_wins() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (a, b) = (package(1), package(2));
    let deck = DeckPackages::new([&a, &b]);
    let mut world = World::serving(&deck, dir.path());
    world.hold = true;

    world.offer(&[a.id()]).expect("first offer");
    world.until("a-planned", |world| world.held.len() == 1);
    world.offer(&[b.id()]).expect("second offer");
    assert_eq!(
        world.service.core().desired(),
        &BTreeSet::from([b.id()]),
        "case=desired"
    );

    world.hold = false;
    let stale = world.held.pop().expect("held");
    assert_eq!(stale.id(), a.id(), "case=held-a");
    world.start(stale);
    world.until("b-installed", |world| world.cached().contains(&b.id()));
    world.quiet();
    let outcomes: Vec<String> = world
        .outcomes
        .iter()
        .map(|(id, outcome)| format!("{}:{outcome:?}", u8::from(*id == a.id())))
        .collect();
    assert_eq!(
        outcomes,
        [
            "1:Stale",
            &format!("0:{:?}", FetchOutcome::Installed(Installed::New))
        ],
        "case=outcomes"
    );
    assert_eq!(
        world.cached(),
        BTreeSet::from([b.id()]),
        "case=a-not-cached"
    );
    assert_eq!(world.deck.calls(METHOD_GET), 2, "case=fetches");
}

// PP-23, PP-24, PP-50: a deck fetches a viewer package by hash only when
// the worker desires or selects it, and the fetch never makes it desired.
#[test]
fn viewer_fetch_serves_desired_or_selected_packages_and_never_desires() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (a, b) = (package(1), package(2));
    let deck = DeckPackages::new([&a, &b]);
    let mut world = World::serving(&deck, dir.path());
    world.offer(&[a.id(), b.id()]).expect("offer");
    world.until("cached", |world| world.cached().len() == 2);
    world.offer(&[b.id()]).expect("narrow offer");

    let refused = world.viewer_fetch(a.id());
    assert!(
        matches!(refused, Err(FetchError::Rejected(PkgError::UnknownPackage))),
        "case=undesired got={refused:?}"
    );
    let desired = world.viewer_fetch(b.id()).expect("desired served");
    assert_eq!(desired, b, "case=desired-verified");

    world
        .service
        .core_mut()
        .set_selected(BTreeSet::from([a.id()]));
    let selected = world.viewer_fetch(a.id()).expect("selected served");
    assert_eq!(selected, a, "case=selected-verified");
    world.quiet();
    assert_eq!(
        world.service.core().desired(),
        &BTreeSet::from([b.id()]),
        "case=still-not-desired"
    );
    assert_eq!(world.deck.calls(METHOD_GET), 2, "case=no-worker-fetch");
}

// PKR-8 and PKR-4: an undecodable request resets the call; a decodable
// one with a bad id answers `invalid_request`.
#[test]
fn malformed_requests_reset_and_bad_ids_are_invalid_requests() {
    let dir = tempfile::tempdir().expect("tempdir");
    let deck = DeckPackages::new([&package(1)]);
    let mut world = World::serving(&deck, dir.path());
    for method in [METHOD_INVENTORY, METHOD_GET] {
        let reset = world.deck_call(move |rpc| {
            Box::pin(async move { rpc.unary_call_bytes(method, &[1, b'a', 0]).await })
        });
        assert!(reset.is_err(), "case={method}-reset got={reset:?}");
    }
    let mut bad = InventoryRequest::of(&deck.ids());
    bad.packages.push("ZZ".to_owned());
    let answer =
        world.deck_call(move |rpc| Box::pin(async move { offer_inventory(&rpc, &bad).await }));
    assert!(
        matches!(answer, Err(FetchError::Rejected(PkgError::InvalidRequest))),
        "case=invalid-request got={answer:?}"
    );
    let code = answer.as_ref().map_err(FetchError::code);
    assert_eq!(code, Err("pkg.invalid_request"), "case=code");
    let mut over = encode_canonical(&(lattice_app_package::PKG_MAX_INVENTORY + 1));
    over.extend([0xff, 0xff]);
    let early = world.deck_call(move |rpc| {
        Box::pin(async move { rpc.unary_call_bytes(METHOD_INVENTORY, &over).await })
    });
    let early: lattice_app_package::InventoryResponse =
        decode_canonical(&early.expect("answered, not reset")).expect("canonical");
    assert_eq!(
        early,
        lattice_app_package::InventoryResponse::Error(PkgError::InvalidRequest),
        "case=pkr-19"
    );
    assert!(world.service.core().desired().is_empty(), "case=pkr-16");
}

fn outcome_of(world: &World, id: PackageId) -> Option<&FetchOutcome> {
    world
        .outcomes
        .iter()
        .find(|(got, _)| *got == id)
        .map(|(_, outcome)| outcome)
}

// PKR-17: a deck that accepts a `pkg.get` and never answers fails that
// fetch at the deadline, and the next missing package proceeds.
#[test]
fn a_silent_deck_fails_the_fetch_at_the_deadline_and_the_next_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (silent, answered) = (package(1), package(2));
    let deck = DeckPackages::new([&silent, &answered]);
    let silent_id = silent.id();
    let mut router = Router::new();
    let honest = deck.clone();
    router.register_unary(METHOD_GET, move |payload: Bytes| {
        let request: GetRequest = decode_canonical(&payload).expect("canonical request");
        let response = honest.get(&request);
        let hang = request.validate() == Ok(silent_id);
        async move {
            if hang {
                std::future::pending::<()>().await;
            }
            Ok(Bytes::from(encode_canonical(&response)))
        }
    });
    let mut world = World::new(router, dir.path());
    world.hold = true;
    world.offer(&[silent_id, answered.id()]).expect("offer");
    world.until("planned", |world| !world.held.is_empty());
    let first = world.held.pop().expect("held");
    world.hold = false;
    if first.id() != silent_id {
        // Order is by identifier; make the silent package go first.
        world.start(first);
        world.until("answered", |world| world.cached().len() == 1);
    } else {
        world.start(first);
    }
    world.until("silent-asked", |world| world.deck.calls(METHOD_GET) >= 1);
    world.quiet();
    assert!(
        outcome_of(&world, silent_id).is_none(),
        "case=still-waiting"
    );

    world.now += PKG_FETCH_DEADLINE;
    world.until("next-ran", |world| world.cached().contains(&answered.id()));
    let outcome = outcome_of(&world, silent_id).expect("outcome");
    assert!(
        matches!(outcome, FetchOutcome::Failed(FetchError::Deadline)),
        "case=deadline got={outcome:?}"
    );
}

// A fetch task dropped before it finishes frees its slot at once.
#[test]
fn a_dropped_fetch_task_lets_the_next_fetch_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (a, b) = (package(1), package(2));
    let deck = DeckPackages::new([&a, &b]);
    let mut world = World::serving(&deck, dir.path());
    world.hold = true;
    world.offer(&[a.id(), b.id()]).expect("offer");
    world.until("planned", |world| !world.held.is_empty());
    let first = world.held.pop().expect("held");
    let rpc = RpcConn::new(world.worker_conn.clone());
    let mut task: Task = Box::pin(world.service.fetch_task(rpc, first));
    let mut cx = Context::from_waker(Waker::noop());
    assert!(task.as_mut().poll(&mut cx).is_pending(), "case=started");
    drop(task);
    world.hold = false;
    world.until("next-ran", |world| world.cached().len() == 1);
    let outcome = outcome_of(&world, first.id()).expect("outcome");
    assert!(
        matches!(outcome, FetchOutcome::Failed(FetchError::Abandoned)),
        "case=abandoned got={outcome:?}"
    );
    let next = if first.id() == a.id() { b.id() } else { a.id() };
    assert_eq!(
        world.cached(),
        BTreeSet::from([next]),
        "case=next-installed"
    );
}
