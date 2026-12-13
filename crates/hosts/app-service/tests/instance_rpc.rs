//! `instance.create` and `instance.close` over an in-memory reliable
//! connection (`docs/specs/app_sdk/00-instance-rpc.md`). R5 has no project
//! records, so the worker's project set holds one fixture project. One
//! thread polls every future round-robin with a no-op waker, so the run is
//! deterministic and bounded.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::collections::BTreeSet;
use std::future::Future;
use std::num::NonZeroU64;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use lattice_app_host::{AppHost, DesiredPackage, ProjectId};
use lattice_app_package::{InstanceMode, Manifest, PackageId, Runner};
use lattice_app_service::{AppService, Entropy};
use lattice_demo_package::{APP_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry};
use lattice_link_contract::NodeId;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::open_replica_channel;
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::Node;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_workspace::{
    IDIR_MAX_INSTANCES, INSTANCES_STREAM, InstanceCloseRequest, InstanceCloseResponse,
    InstanceCreateRequest, InstanceCreateResponse, InstanceError, InstanceId,
    METHOD_INSTANCE_CLOSE, METHOD_INSTANCE_CREATE, decode_canonical, encode_canonical,
    instance_state_stream_name,
};
use tokio::sync::{mpsc, oneshot};

/// The R5 fixture project of the worker's project set (IR-19).
const FIXTURE_PROJECT: &str = "f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1f1";
const OTHER_PROJECT: &str = "22222222222222222222222222222222";
const PANE_APP: &str = "dev.test.pane";
const WORKER_APP: &str = "dev.test.worker";
const MAX_STEPS: usize = 20_000;

type Task = Pin<Box<dyn Future<Output = ()>>>;
type MemoryIncoming = Incoming<MemorySendStream, MemoryRecvStream>;

fn manifest(app: &str, mode: InstanceMode) -> (PackageId, Manifest) {
    let manifest = Manifest::try_new(
        app.to_owned(),
        "1.0.0",
        "lattice:app@1.0.0",
        mode,
        Runner::Wasm,
        Vec::new(),
    )
    .expect("valid manifest");
    (PackageId::of_bytes(format!("{app}@1").as_bytes()), manifest)
}

/// The demo app plus a second pane app and a worker-mode app that reuse
/// its compiled runner, reconciled against the fixture project.
fn fixture_host() -> AppHost {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let runner = Arc::new(engine.compile_runner(RUNNER_COMPONENT).expect("runner"));
    let packages = [
        (APP_ID, InstanceMode::Pane),
        (PANE_APP, InstanceMode::Pane),
        (WORKER_APP, InstanceMode::Worker),
    ]
    .map(|(app, mode)| {
        let (id, manifest) = manifest(app, mode);
        DesiredPackage::new(id, manifest, SCHEMA_VERSION, demo_registry, runner.clone())
    });
    let fixture = ProjectId::new(FIXTURE_PROJECT).expect("fixture project");
    let mut host = AppHost::new().expect("host");
    let mut next = 0_u64;
    let mut incarnations = || {
        next += 1;
        NonZeroU64::new(next).expect("nonzero")
    };
    let applied = host.reconcile(&packages, BTreeSet::from([fixture]), &mut incarnations);
    assert_eq!(applied.len(), 1, "only the worker-mode app starts");
    host
}

/// Deterministic entropy: byte `n` of draw `k` is `seed + k`, so draws
/// differ and an iid repeats only when the test repeats a seed.
fn seeded(seeds: Vec<u8>) -> Entropy {
    let mut draws = seeds.into_iter().cycle();
    Box::new(move |out: &mut [u8]| {
        let byte = draws.next().unwrap_or(0);
        out.fill(byte);
        true
    })
}

/// A counter of distinct draws: draw `k` fills every byte with `k + 1`.
fn counting() -> Entropy {
    let mut next = 0_u8;
    Box::new(move |out: &mut [u8]| {
        next = next.wrapping_add(1);
        out.fill(next);
        true
    })
}

struct World {
    service: AppService,
    router: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<MemoryIncoming>,
    client: Rc<RpcConn<MemoryConn>>,
    tasks: Vec<Task>,
}

impl World {
    fn new(entropy: Entropy) -> Self {
        let (client_end, worker_end) =
            conn_pair(NodeId::from_bytes([1; 32]), NodeId::from_bytes([2; 32])).expect("pair");
        let service = AppService::with_entropy(fixture_host(), entropy);
        let mut router = MethodRouter::new();
        service.register(&mut router);
        let (incoming_tx, incoming) = mpsc::channel(16);
        let worker = RpcConn::new(worker_end);
        let accept: Task = Box::pin(async move {
            while let Ok(next) = worker.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        });
        Self {
            service,
            router: Rc::new(router),
            incoming,
            client: Rc::new(RpcConn::new(client_end)),
            tasks: vec![accept],
        }
    }

    fn step(&mut self) {
        let mut cx = Context::from_waker(Waker::noop());
        self.tasks
            .retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
        while let Ok(next) = self.incoming.try_recv() {
            match next {
                Incoming::Call(call) => {
                    let router = Rc::clone(&self.router);
                    self.tasks.push(Box::pin(async move {
                        // Dispatch errors are resets the client observes.
                        drop(router.dispatch(call).await);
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
        self.service.pump().expect("pump");
    }

    fn call_bytes(&mut self, method: &'static str, payload: Vec<u8>) -> Result<Bytes, RpcError> {
        let (tx, mut rx) = oneshot::channel();
        let client = Rc::clone(&self.client);
        self.tasks.push(Box::pin(async move {
            drop(tx.send(client.unary_call_bytes(method, &payload).await));
        }));
        for _ in 0..MAX_STEPS {
            self.step();
            if let Ok(response) = rx.try_recv() {
                return response;
            }
            thread::sleep(Duration::from_micros(100));
        }
        panic!("case=call-timeout method={method}");
    }

    fn create(&mut self, app: &str, project: &str) -> InstanceCreateResponse {
        let request = InstanceCreateRequest {
            app: app.to_owned(),
            project: project.to_owned(),
        };
        let bytes = self
            .call_bytes(METHOD_INSTANCE_CREATE, encode_canonical(&request))
            .expect("answered");
        decode_canonical(&bytes).expect("canonical response")
    }

    fn created(&mut self, app: &str) -> InstanceId {
        match self.create(app, FIXTURE_PROJECT) {
            InstanceCreateResponse::Ok(iid) => InstanceId::new(&iid).expect("ID-25 iid"),
            refused => panic!("case=create-refused got={refused:?}"),
        }
    }

    fn close(&mut self, iid: &str) -> InstanceCloseResponse {
        let request = InstanceCloseRequest {
            iid: iid.to_owned(),
        };
        let bytes = self
            .call_bytes(METHOD_INSTANCE_CLOSE, encode_canonical(&request))
            .expect("answered");
        decode_canonical(&bytes).expect("canonical response")
    }

    fn field(&self, iid: &InstanceId, name: &str) -> Option<Node> {
        let Some(Node::Map(records)) = self.service.host().owner().state(INSTANCES_STREAM) else {
            panic!("directory missing");
        };
        match records.get(iid.as_str())? {
            Node::Object(object) => object.fields.get(name).cloned(),
            _ => None,
        }
    }

    fn record_count(&self) -> usize {
        match self.service.host().owner().state(INSTANCES_STREAM) {
            Some(Node::Map(records)) => records.len(),
            _ => panic!("directory missing"),
        }
    }
}

/// A live replica of `/instances/<iid>/state` and whether its driver ended.
struct Subscription {
    replica: Replica,
    link: oneshot::Receiver<lattice_sync_channel::ReplicaLink>,
    open: Option<lattice_sync_channel::ReplicaLink>,
    ended: oneshot::Receiver<()>,
}

fn subscribe(world: &mut World, iid: &InstanceId) -> Subscription {
    let replica = Replica::new(ReplicaConfig {
        stream: instance_state_stream_name(iid),
        schema_version: SCHEMA_VERSION,
        registry: demo_registry(),
    })
    .expect("replica");
    let (link_tx, link) = oneshot::channel();
    let (ended_tx, ended) = oneshot::channel();
    let client = Rc::clone(&world.client);
    world.tasks.push(Box::pin(async move {
        let (driver, link) = open_replica_channel(&client).await.expect("open");
        drop(link_tx.send(link));
        drop(driver.serve().await);
        // The receiver outlives the task, so the send cannot fail.
        let _ended = ended_tx.send(());
    }));
    let mut subscription = Subscription {
        replica,
        link,
        open: None,
        ended,
    };
    for _ in 0..MAX_STEPS {
        world.step();
        if subscription.open.is_none() {
            subscription.open = subscription.link.try_recv().ok();
        }
        if let Some(link) = subscription.open.as_mut() {
            link.pump(&mut subscription.replica);
        }
        if subscription.replica.phase() == Phase::Live {
            return subscription;
        }
        thread::sleep(Duration::from_micros(100));
    }
    panic!("case=replica-timeout");
}

#[test]
fn ir11_create_starts_a_running_pane_record_and_serves_its_state_stream() {
    let mut world = World::new(counting());
    let iid = world.created(APP_ID);
    assert_eq!(world.field(&iid, "mode"), Some(Node::string("pane")));
    assert_eq!(world.field(&iid, "phase"), Some(Node::string("running")));
    assert_eq!(
        world.field(&iid, "project"),
        Some(Node::string(FIXTURE_PROJECT)),
        "IM-8"
    );
    // SP-73: the incarnation is the injected random draw, never a counter.
    let status = world.service.host().instance_status(iid.as_str());
    assert_eq!(status.map(|s| s.incarnation), Some(0x0101_0101_0101_0101));
    let subscription = subscribe(&mut world, &iid);
    assert_eq!(subscription.replica.watermark(), 0);
}

#[test]
fn ir20_create_refusals_follow_the_check_order() {
    let mut world = World::new(counting());
    let cases = [
        (
            "unknown app",
            "dev.test.nope",
            "bad",
            InstanceError::UnknownApp,
        ),
        ("scoped app", WORKER_APP, "bad", InstanceError::NotPaneMode),
        (
            "unknown project",
            PANE_APP,
            OTHER_PROJECT,
            InstanceError::UnknownProject,
        ),
        (
            "invalid project",
            PANE_APP,
            "bad",
            InstanceError::UnknownProject,
        ),
    ];
    for (name, app, project, want) in cases {
        let got = world.create(app, project);
        assert_eq!(got, InstanceCreateResponse::Error(want), "case={name}");
    }
    assert_eq!(world.record_count(), 1, "only the worker singleton exists");
}

#[test]
fn ir20_limit_reached_after_the_project_check() {
    let mut world = World::new(counting());
    while world.record_count() < IDIR_MAX_INSTANCES {
        world.created(PANE_APP);
    }
    let cases = [
        (
            "project before limit",
            OTHER_PROJECT,
            InstanceError::UnknownProject,
        ),
        ("limit", FIXTURE_PROJECT, InstanceError::LimitReached),
    ];
    for (name, project, want) in cases {
        let got = world.create(PANE_APP, project);
        assert_eq!(got, InstanceCreateResponse::Error(want), "case={name}");
    }
}

#[test]
fn create_draws_again_when_the_random_iid_is_taken() {
    // The second create draws seed 7 again, collides, and redraws seed 8.
    let mut world = World::new(seeded(vec![7, 7, 8]));
    let first = world.created(PANE_APP);
    let second = world.created(PANE_APP);
    assert_ne!(first, second);
    assert_eq!(second.as_str(), "08".repeat(16));
}

#[test]
fn sp73_create_draws_again_on_a_zero_incarnation() {
    // Seed 0 fills the incarnation bytes with zero; the redraw uses seed 9.
    let mut world = World::new(seeded(vec![0, 9]));
    let iid = world.created(PANE_APP);
    assert_eq!(iid.as_str(), "09".repeat(16));
    let status = world.service.host().instance_status(iid.as_str());
    assert_eq!(status.map(|s| s.incarnation), Some(0x0909_0909_0909_0909));
}

#[test]
fn ir9_malformed_requests_and_entropy_failure_reset_the_call() {
    let mut world = World::new(seeded(vec![7]));
    let mut trailing = encode_canonical(&InstanceCreateRequest {
        app: PANE_APP.to_owned(),
        project: FIXTURE_PROJECT.to_owned(),
    });
    trailing.push(0);
    let got = world.call_bytes(METHOD_INSTANCE_CREATE, trailing);
    assert!(got.is_err(), "case=create-trailing got={got:?}");
    let got = world.call_bytes(METHOD_INSTANCE_CLOSE, vec![0xff]);
    assert!(got.is_err(), "case=close-malformed got={got:?}");
    assert_eq!(world.record_count(), 1, "nothing created");
    world.created(PANE_APP);
    // Every later draw repeats seed 7, so the draws run out (RPC-19).
    let request = InstanceCreateRequest {
        app: PANE_APP.to_owned(),
        project: FIXTURE_PROJECT.to_owned(),
    };
    let got = world.call_bytes(METHOD_INSTANCE_CREATE, encode_canonical(&request));
    assert!(got.is_err(), "case=draws-exhausted got={got:?}");
    assert_eq!(world.record_count(), 2);
}

#[test]
fn ir16_ir17_close_removes_the_record_and_retires_the_stream() {
    let mut world = World::new(counting());
    let iid = world.created(APP_ID);
    let mut subscription = subscribe(&mut world, &iid);
    let tip = world.service.host().owner().tip(INSTANCES_STREAM);
    assert_eq!(world.close(iid.as_str()), InstanceCloseResponse::Ok);
    // One commit shows phase `closing`, the next removes the record (ID-5).
    let tip_after = world.service.host().owner().tip(INSTANCES_STREAM);
    assert_eq!(tip_after, tip.map(|tip| tip + 2));
    assert_eq!(world.field(&iid, "phase"), None);
    let stream = instance_state_stream_name(&iid);
    assert_eq!(world.service.host().owner().state(&stream), None, "SP-104");
    for _ in 0..MAX_STEPS {
        world.step();
        if let Some(link) = subscription.open.as_mut() {
            link.pump(&mut subscription.replica);
        }
        if subscription.ended.try_recv().is_ok() {
            return;
        }
        thread::sleep(Duration::from_micros(100));
    }
    panic!("case=driver-still-serving-a-retired-stream");
}

#[test]
fn ir10_ir14_close_refuses_unknown_and_scoped_instances() {
    let mut world = World::new(counting());
    let iid = world.created(PANE_APP);
    assert_eq!(world.close(iid.as_str()), InstanceCloseResponse::Ok);
    let scoped = lattice_app_host::scoped_iid(InstanceMode::Worker, WORKER_APP, None);
    let cases = [
        (
            "retried after removal",
            iid.as_str(),
            InstanceError::UnknownInstance,
        ),
        ("bad encoding", "not-an-iid", InstanceError::UnknownInstance),
        ("absent", OTHER_PROJECT, InstanceError::UnknownInstance),
        ("scoped", scoped.as_str(), InstanceError::NotPaneMode),
    ];
    for (name, target, want) in cases {
        let got = world.close(target);
        assert_eq!(got, InstanceCloseResponse::Error(want), "case={name}");
    }
    assert_eq!(world.field(&scoped, "phase"), Some(Node::string("running")));
}
