//! App service over an in-memory reliable connection with the real demo
//! runner component. One thread polls every future round-robin with a no-op
//! waker, so the run is deterministic and bounded.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use lattice_app_host::{AppHost, AppPackage};
use lattice_app_service::AppService;
use lattice_demo_common::decode_demo_state;
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_link_contract::NodeId;
use lattice_reliable_memory::{MemoryConn, MemoryRecvStream, MemorySendStream, conn_pair};
use lattice_rpc::{Incoming, MethodRouter, RpcConn, RpcError};
use lattice_sync_channel::open_replica_channel;
use lattice_sync_replica::{Phase, Replica, ReplicaConfig};
use lattice_sync_state::encode_node;
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::{IntentResult, decode_intent_result};
use lattice_workspace::{InstanceId, instance_state_stream_name};
use tokio::sync::{mpsc, oneshot};

const IID: &str = "0123456789abcdef0123456789abcdef";
const OTHER_IID: &str = "fedcba9876543210fedcba9876543210";
const MAX_STEPS: usize = 20_000;

type Task = Pin<Box<dyn Future<Output = ()>>>;
type MemoryIncoming = Incoming<MemorySendStream, MemoryRecvStream>;

fn iid(text: &str) -> InstanceId {
    InstanceId::new(text).expect("valid iid")
}

fn demo_host() -> AppHost {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let runner = engine.compile_runner(RUNNER_COMPONENT).expect("runner");
    let mut host = AppHost::new().expect("host");
    host.register_package(AppPackage {
        app_id: APP_ID.to_owned(),
        package_id: CANONICAL_PACKAGE_ID.to_owned(),
        schema_version: SCHEMA_VERSION,
        registry: demo_registry,
        runner_factory: Arc::new(runner),
        process_using: false,
        queries: Vec::new(),
    })
    .expect("package");
    host
}

/// Worker side plus a client connection and a round-robin task list.
struct World {
    service: AppService,
    router: Rc<MethodRouter<MemorySendStream>>,
    incoming: mpsc::Receiver<MemoryIncoming>,
    client: Rc<RpcConn<MemoryConn>>,
    tasks: Vec<Task>,
}

impl World {
    fn new() -> Self {
        let (client_end, worker_end) =
            conn_pair(NodeId::from_bytes([1; 32]), NodeId::from_bytes([2; 32])).expect("pair");
        let mut service = AppService::new(demo_host());
        service
            .host_mut()
            .start_instance(APP_ID, iid(IID), 1)
            .expect("start");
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

    fn call(
        &mut self,
        action: &str,
        target: &str,
        payload: &[u8],
    ) -> Result<IntentResult, RpcError> {
        let (tx, mut rx) = oneshot::channel();
        let client = Rc::clone(&self.client);
        let method = format!("app.{APP_ID}.{target}.{action}");
        let payload = payload.to_vec();
        self.tasks.push(Box::pin(async move {
            let response = client.unary_call_bytes(&method, &payload).await;
            drop(tx.send(response));
        }));
        for _ in 0..MAX_STEPS {
            self.step();
            if let Ok(response) = rx.try_recv() {
                return response
                    .map(|bytes: Bytes| decode_intent_result(&bytes).expect("canonical"));
            }
            thread::sleep(Duration::from_micros(100));
        }
        panic!("case=call-timeout action={action}");
    }

    fn state(&self) -> (Option<u64>, f64, String) {
        let stream = instance_state_stream_name(&iid(IID));
        let owner = self.service.host().owner();
        let node = owner.state(&stream).expect("state stream");
        let state = decode_demo_state(&encode_node(node)).expect("demo state");
        (owner.tip(&stream), state.count(), state.note().to_owned())
    }
}

#[test]
fn app_prefix_routes_increment_to_the_demo_runner() {
    let mut world = World::new();
    assert_eq!(world.state(), (Some(0), 0.0, String::new()), "case=initial");
    let result = world.call("increment", IID, &[]).expect("served");
    assert_eq!(result, IntentResult::Ok, "case=ok");
    assert_eq!(
        world.state(),
        (Some(1), 1.0, String::new()),
        "case=incremented"
    );
}

#[test]
fn commit_precedes_ok() {
    let mut world = World::new();
    for want in 1..=3_u64 {
        let result = world.call("increment", IID, &[]).expect("served");
        // The answer is observed only after the pump that committed it.
        assert_eq!(result, IntentResult::Ok, "case=ok-{want}");
        assert_eq!(world.state().0, Some(want), "case=tip-at-ok-{want}");
    }
}

#[test]
fn unknown_iid_resets_without_dispatch() {
    let mut world = World::new();
    let result = world.call("increment", OTHER_IID, &[]);
    assert!(result.is_err(), "case=reset got={result:?}");
    let result = world.call("increment", "not-an-iid", &[]);
    assert!(result.is_err(), "case=bad-grammar got={result:?}");
    assert_eq!(
        world.state(),
        (Some(0), 0.0, String::new()),
        "case=unchanged"
    );
}

#[test]
fn set_note_round_trips_and_invalid_payload_is_an_app_error() {
    let mut world = World::new();
    let payload = [2, b'h', b'i'];
    let result = world.call("set_note", IID, &payload).expect("served");
    assert_eq!(result, IntentResult::Ok, "case=set-note");
    assert_eq!(world.state(), (Some(1), 0.0, "hi".to_owned()), "case=note");
    let result = world.call("increment", IID, &[1]).expect("served");
    assert!(
        matches!(result, IntentResult::Error(_)),
        "case=app-error got={result:?}"
    );
    assert_eq!(
        world.state(),
        (Some(1), 0.0, "hi".to_owned()),
        "case=no-change"
    );
}

#[test]
fn accepted_sync_channel_serves_the_instance_state_stream() {
    let mut world = World::new();
    let stream = instance_state_stream_name(&iid(IID));
    let mut replica = Replica::new(ReplicaConfig {
        stream,
        schema_version: SCHEMA_VERSION,
        registry: demo_registry(),
    })
    .expect("replica");
    let (opened_tx, mut opened) = oneshot::channel();
    let client = Rc::clone(&world.client);
    world.tasks.push(Box::pin(async move {
        let (driver, link) = open_replica_channel(&client).await.expect("open");
        drop(opened_tx.send(link));
        drop(driver.serve().await);
    }));
    let mut link = None;
    let mut converged = |world: &mut World, replica: &mut Replica, want: u64| {
        for _ in 0..MAX_STEPS {
            world.step();
            if link.is_none() {
                link = opened.try_recv().ok();
            }
            if let Some(link) = link.as_mut() {
                link.pump(replica);
            }
            if replica.phase() == Phase::Live && replica.watermark() == want {
                return;
            }
            thread::sleep(Duration::from_micros(100));
        }
        panic!("case=replica-timeout want={want}");
    };
    converged(&mut world, &mut replica, 0);
    let result = world.call("increment", IID, &[]).expect("served");
    assert_eq!(result, IntentResult::Ok, "case=ok");
    converged(&mut world, &mut replica, 1);
}
