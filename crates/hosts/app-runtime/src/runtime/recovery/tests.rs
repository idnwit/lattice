//! Restore semantics tests: pre-slot failures stay pending and retry, the
//! directory bound keeps the remaining fact, and reconcile errors defer.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bytes::Bytes;
use lattice_app_host::{
    AppHostError, AppPackage, CreationFact, DesiredPackage, InstancePhase, ProjectId, RunnerDriver,
    RunnerFactory,
};
use lattice_app_package::{InstanceMode, PackageId};
use lattice_link_contract::NodeId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_reliable_memory::conn_pair;
use lattice_rpc::{Incoming, MethodRouter, RpcConn};
use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Node, Registry, StreamValidator, encode_node};
use lattice_wasm_engine::{EngineLimits, WasmEngine, WasmEngineError};
use lattice_workspace::{
    IDIR_MAX_INSTANCES, INSTANCES_STREAM, InstanceCloseRequest, InstanceCloseResponse, InstanceId,
    METHOD_INSTANCE_CLOSE, decode_canonical, encode_canonical, instances_registry_v1,
};
use std::num::NonZeroU64;
use tokio::sync::{mpsc, oneshot};

use super::super::WorkerRuntime;
use crate::instance_store::InstanceStore;

const PROJECT: &str = "5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
const ABSENT: &str = "7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c7c";
const PACKAGE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct NoopRunner;

impl RunnerDriver for NoopRunner {
    fn init(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn load(&mut self, _state: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn intent(&mut self, _method: &str, _payload: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        Ok(encode_node(&Node::Map(BTreeMap::new())))
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn is_dead(&self) -> bool {
        false
    }
}

struct NoopFactory;

impl RunnerFactory for NoopFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(NoopRunner))
    }
}

fn fixed_entropy() -> lattice_app_service::Entropy {
    Box::new(|out: &mut [u8]| {
        out.fill(0x22);
        true
    })
}

fn fact(index: u32, project: &str) -> CreationFact {
    let iid = InstanceId::new(&format!("{index:032x}")).expect("iid");
    CreationFact::try_new(
        iid,
        "dev.lattice.sample".to_owned(),
        PACKAGE.to_owned(),
        InstanceMode::Pane,
        ProjectId::new(project).expect("project"),
        String::new(),
    )
    .expect("fact")
}

fn runtime_with_facts(dir: &std::path::Path, facts: &[CreationFact]) -> WorkerRuntime<MemoryStore> {
    let (store, _) = InstanceStore::load(dir).expect("store");
    store.write(facts).expect("write facts");
    let (store, loaded) = InstanceStore::load(dir).expect("reload");
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let runtime = WorkerRuntime::with_entropy(cache, engine, fixed_entropy()).expect("runtime");
    let mut runtime = runtime.with_instance_store(store, loaded);
    runtime.set_projects(BTreeSet::from([ProjectId::new(PROJECT).expect("project")]));
    runtime
}

fn re_register(runtime: &mut WorkerRuntime<MemoryStore>, incarnation: u64, registry: Registry) {
    let host = runtime.apps.host_mut();
    let current = host
        .owner()
        .state(INSTANCES_STREAM)
        .cloned()
        .expect("directory");
    let owner = host.owner_mut();
    assert!(owner.remove_stream(INSTANCES_STREAM));
    owner
        .register_stream(StreamSpec::memory(
            INSTANCES_STREAM,
            incarnation,
            1,
            current,
            registry,
        ))
        .expect("re-register");
}

struct RejectNonEmptyDirectory;

impl StreamValidator for RejectNonEmptyDirectory {
    fn validate(&self, root: &Node) -> bool {
        matches!(root, Node::Map(entries) if entries.is_empty())
    }
}

struct RejectEmptyDirectory;

impl StreamValidator for RejectEmptyDirectory {
    fn validate(&self, root: &Node) -> bool {
        matches!(root, Node::Map(entries) if !entries.is_empty())
    }
}

#[test]
fn idr17_directory_commit_failure_keeps_the_fact_pending_and_retries() {
    let dir = tempfile::tempdir().expect("dir");
    let only = fact(1, ABSENT);
    let iid = only.iid().clone();
    let mut runtime = runtime_with_facts(dir.path(), std::slice::from_ref(&only));
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectNonEmptyDirectory),
    );
    let now = Instant::now();
    let pump = runtime.pump(now).expect("pump");
    assert_eq!(pump.restored, 0, "case=nothing resolved");
    assert_eq!(runtime.pending_panes.len(), 1, "case=fact pending");
    assert!(runtime.restore_retry.at.is_some(), "case=retry scheduled");
    assert!(
        runtime.host().instance_status(iid.as_str()).is_none(),
        "case=no slot"
    );
    let (_, still) = InstanceStore::load(dir.path()).expect("store");
    assert_eq!(still.len(), 1, "case=fact still stored");
    re_register(&mut runtime, 3, instances_registry_v1());
    let pump = runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert_eq!(pump.restored, 1, "case=retried and resolved");
    assert!(runtime.pending_panes.is_empty(), "case=pending cleared");
    assert!(runtime.restore_retry.at.is_none(), "case=retry cleared");
    let status = runtime
        .host()
        .instance_status(iid.as_str())
        .expect("failed slot exists");
    assert_eq!(status.phase, InstancePhase::Failed, "case=failed");
}

fn prefill_worker(runtime: &mut WorkerRuntime<MemoryStore>) {
    let package = AppPackage {
        app_id: "dev.test.worker".to_owned(),
        package_id: PACKAGE.to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(NoopFactory),
        process_using: false,
        queries: Vec::new(),
    };
    runtime
        .apps
        .host_mut()
        .register_package(package)
        .expect("package");
    runtime
        .apps
        .host_mut()
        .start_instance(
            "dev.test.worker",
            InstanceId::new("f".repeat(32).as_str()).expect("prefill iid"),
            1,
        )
        .expect("prefilled");
}

#[test]
fn idr17_directory_bound_keeps_the_unresolved_fact_pending_and_retries() {
    let dir = tempfile::tempdir().expect("dir");
    let facts: Vec<CreationFact> = (0..IDIR_MAX_INSTANCES as u32)
        .map(|index| fact(index, ABSENT))
        .collect();
    let last = facts[facts.len() - 1].iid().clone();
    let first = facts[0].iid().clone();
    let mut runtime = runtime_with_facts(dir.path(), &facts);
    prefill_worker(&mut runtime);
    let now = Instant::now();
    let pump = runtime.pump(now).expect("pump");
    assert_eq!(
        pump.restored,
        IDIR_MAX_INSTANCES - 1,
        "case=bound held the last fact"
    );
    assert_eq!(runtime.pending_panes.len(), 1, "case=last fact pending");
    assert!(
        runtime.host().instance_status(last.as_str()).is_none(),
        "case=no slot"
    );
    let closed = runtime
        .apps
        .host_mut()
        .begin_pane_close(first.as_str())
        .expect("close failed pane");
    runtime
        .apps
        .host_mut()
        .finish_close(&closed)
        .expect("finish close");
    let (_, stored) = InstanceStore::load(dir.path()).expect("store");
    assert_eq!(
        stored.len(),
        IDIR_MAX_INSTANCES - 1,
        "case=close kept pending"
    );
    assert!(
        stored.iter().any(|fact| fact.iid() == &last),
        "case=pending fact preserved in store"
    );
    let pump = runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert_eq!(pump.restored, 1, "case=retried after capacity freed");
    assert!(runtime.pending_panes.is_empty(), "case=no pending");
    assert_eq!(
        runtime
            .host()
            .instance_status(last.as_str())
            .map(|status| status.phase),
        Some(InstancePhase::Failed),
        "case=resolved failed slot"
    );
}

#[test]
fn reconcile_errors_are_not_marked_reconciled() {
    // Reconcile error path through the same deferral used by Stop errors.
    let dir = tempfile::tempdir().expect("dir");
    let (mut cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let id = PackageId::parse(lattice_demo_package::CANONICAL_PACKAGE_ID).expect("demo id");
    cache
        .install(&id, lattice_demo_package::PACKAGE_BYTES)
        .expect("install demo");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let mut runtime = WorkerRuntime::with_entropy(cache, engine, fixed_entropy()).expect("runtime");
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        crate::StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    runtime.set_projects(BTreeSet::new());
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectNonEmptyDirectory),
    );
    let inventory = lattice_app_package::InventoryRequest::of(&[id]);
    let response = runtime.packages.core_mut().inventory(
        lattice_link_contract::NodeId::from_bytes([9; 32]),
        &inventory,
    );
    assert_eq!(
        response,
        lattice_app_package::InventoryResponse::Ok,
        "case=inventory"
    );
    let now = Instant::now();
    let pump = runtime.pump(now).expect("pump");
    assert!(
        pump.reconciled
            .iter()
            .any(|(_, outcome)| matches!(outcome, Err(AppHostError::Owner(_)))),
        "case=action error surfaced"
    );
    assert!(runtime.reconciled.is_none(), "case=not marked reconciled");
    assert!(runtime.reconcile_retry.at.is_some(), "case=deferred retry");
    re_register(&mut runtime, 3, instances_registry_v1());
    let pump = runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert!(
        pump.reconciled.iter().all(|(_, outcome)| outcome.is_ok()),
        "case=retry succeeds"
    );
    assert!(runtime.reconciled.is_some(), "case=marked reconciled");
    assert!(
        runtime.reconcile_retry.at.is_none(),
        "case=reconcile retry cleared"
    );
    let _ = dir;
}

fn pane_runtime() -> WorkerRuntime<MemoryStore> {
    let (cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let mut runtime = WorkerRuntime::with_entropy(cache, engine, fixed_entropy()).expect("runtime");
    let manifest = lattice_app_package::Manifest::try_new(
        "dev.lattice.pane".to_owned(),
        "1.0.0",
        "lattice:app@1.0.0",
        InstanceMode::Pane,
        lattice_app_package::Runner::Wasm,
        Vec::new(),
    )
    .expect("manifest");
    let desired = DesiredPackage::new(
        PackageId::parse(PACKAGE).expect("package id"),
        manifest,
        1,
        Registry::new,
        Arc::new(NoopFactory),
    );
    let project = ProjectId::new(PROJECT).expect("project");
    let mut next = 0_u64;
    let mut incarnations = || {
        next += 1;
        NonZeroU64::new(next).expect("nonzero")
    };
    runtime.apps.host_mut().reconcile(
        &[desired],
        BTreeSet::from([project.clone()]),
        &mut incarnations,
    );
    runtime.set_projects(BTreeSet::from([project]));
    runtime
}

#[test]
fn idr20_finish_close_failure_is_retried_by_pump() {
    let mut runtime = pane_runtime();
    let iid = runtime
        .apps
        .host_mut()
        .create_pane_instance("dev.lattice.pane", PROJECT, [9; 16], NonZeroU64::MIN)
        .expect("created");
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectEmptyDirectory),
    );
    assert_eq!(
        runtime.apps.host_mut().begin_pane_close(iid.as_str()),
        Ok(iid.clone())
    );
    assert!(runtime.apps.host_mut().finish_close(&iid).is_err());
    assert!(runtime.apps.host().has_pending_closes(), "case=queued");
    assert!(runtime.apps.host().host_error().is_some(), "case=surfaced");
    re_register(&mut runtime, 3, instances_registry_v1());
    runtime.pump(Instant::now()).expect("pump");
    assert!(!runtime.apps.host().has_pending_closes(), "case=retried");
    assert!(
        runtime.apps.host().instance_status(iid.as_str()).is_none(),
        "case=removed"
    );
    assert!(runtime.close_retry.at.is_none(), "case=close retry cleared");
}

#[tokio::test]
async fn ready_is_pending_after_successful_retry_and_transition_to_pending() {
    let dir = tempfile::tempdir().expect("dir");
    let only = fact(1, ABSENT);
    let mut runtime = runtime_with_facts(dir.path(), std::slice::from_ref(&only));
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectNonEmptyDirectory),
    );
    let now = Instant::now();
    runtime.pump(now).expect("failing pump");
    assert!(runtime.restore_retry.at.is_some(), "case=failure deferred");
    re_register(&mut runtime, 3, instances_registry_v1());
    runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert!(runtime.restore_retry.at.is_none(), "case=cleared");
    assert!(
        tokio::time::timeout(Duration::from_millis(20), runtime.ready())
            .await
            .is_err(),
        "case=ready waits after cleared retry"
    );
    runtime.close_retry.defer(now);
    runtime.set_projects(BTreeSet::from([ProjectId::new(PROJECT).expect("project")]));
    runtime
        .pump(now + Duration::from_secs(2))
        .expect("close retry pump");
    assert!(runtime.close_retry.at.is_none(), "case=close cleared");
    assert!(
        tokio::time::timeout(Duration::from_millis(20), runtime.ready())
            .await
            .is_err(),
        "case=ready waits after close retry cleared"
    );
}

#[test]
fn transition_to_pending_clears_the_restore_retry_deadline() {
    let dir = tempfile::tempdir().expect("dir");
    let missing = "1".repeat(64);
    let iid = InstanceId::new("0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b").expect("iid");
    let fact = CreationFact::try_new(
        iid,
        "dev.lattice.sample".to_owned(),
        missing,
        InstanceMode::Pane,
        ProjectId::new(PROJECT).expect("project"),
        String::new(),
    )
    .expect("fact");
    let mut runtime = runtime_with_facts(dir.path(), &[fact]);
    let now = Instant::now();
    runtime.restore_retry.defer(now);
    runtime.pump(now + Duration::from_secs(2)).expect("pump");
    assert_eq!(runtime.pending_panes.len(), 1, "case=still pending");
    assert!(runtime.restore_retry.at.is_none(), "case=no retry deadline");
}

type TestTask = Pin<Box<dyn Future<Output = ()>>>;

/// Sends `instance.close` through the registered router and pumps the
/// worker runtime until the response arrives.
fn rpc_close(runtime: &mut WorkerRuntime<MemoryStore>, iid: &InstanceId) -> InstanceCloseResponse {
    let deck = NodeId::from_bytes([7; 32]);
    let mut router = MethodRouter::new();
    runtime.register(&mut router, deck);
    let router = Rc::new(router);
    let (client, worker) = conn_pair(deck, NodeId::from_bytes([8; 32])).expect("pair");
    let client = RpcConn::new(client);
    let worker = RpcConn::new(worker);
    let (incoming_tx, mut incoming) = mpsc::channel(16);
    let (tx, mut rx) = oneshot::channel::<Result<Bytes, lattice_rpc::RpcError>>();
    let payload = encode_canonical(&InstanceCloseRequest {
        iid: iid.as_str().to_owned(),
    });
    let mut tasks: Vec<TestTask> = vec![
        Box::pin(async move {
            while let Ok(next) = worker.accept().await {
                if incoming_tx.send(next).await.is_err() {
                    return;
                }
            }
        }),
        Box::pin(async move {
            drop(
                tx.send(
                    client
                        .unary_call_bytes(METHOD_INSTANCE_CLOSE, &payload)
                        .await,
                ),
            );
        }),
    ];
    for _ in 0..20_000 {
        let mut cx = Context::from_waker(Waker::noop());
        tasks.retain_mut(|task| task.as_mut().poll(&mut cx) == Poll::Pending);
        while let Ok(next) = incoming.try_recv() {
            if let Incoming::Call(call) = next {
                let router = Rc::clone(&router);
                tasks.push(Box::pin(async move {
                    drop(router.dispatch(call).await);
                }));
            }
        }
        runtime.pump(Instant::now()).expect("pump");
        if let Ok(response) = rx.try_recv() {
            let bytes = response.expect("close answered");
            return decode_canonical(&bytes).expect("canonical close response");
        }
        std::thread::sleep(Duration::from_micros(50));
    }
    panic!("case=close rpc timeout");
}

#[test]
fn finish_close_service_path_is_retried_by_pump() {
    let mut runtime = pane_runtime();
    let iid = runtime
        .apps
        .host_mut()
        .create_pane_instance("dev.lattice.pane", PROJECT, [11; 16], NonZeroU64::MIN)
        .expect("created");
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectEmptyDirectory),
    );
    assert_eq!(
        rpc_close(&mut runtime, &iid),
        InstanceCloseResponse::Ok,
        "case=close answer"
    );
    assert!(runtime.apps.host().has_pending_closes(), "case=queued");
    assert!(runtime.apps.host().host_error().is_some(), "case=surfaced");
    assert_eq!(
        runtime
            .apps
            .host()
            .instance_status(iid.as_str())
            .map(|status| status.phase),
        Some(InstancePhase::Closing),
        "case=closing kept"
    );
    re_register(&mut runtime, 3, instances_registry_v1());
    runtime
        .pump(Instant::now() + Duration::from_secs(2))
        .expect("retry pump");
    assert!(!runtime.apps.host().has_pending_closes(), "case=retried");
    assert!(
        runtime.apps.host().instance_status(iid.as_str()).is_none(),
        "case=removed"
    );
    assert!(runtime.close_retry.at.is_none(), "case=close retry cleared");
}

#[tokio::test]
async fn reverted_inventory_clears_the_reconcile_retry_deadline() {
    let (mut cache, _) = PackageCache::open(MemoryStore::new()).expect("cache");
    let id = PackageId::parse(lattice_demo_package::CANONICAL_PACKAGE_ID).expect("demo id");
    cache
        .install(&id, lattice_demo_package::PACKAGE_BYTES)
        .expect("install demo");
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let mut runtime = WorkerRuntime::with_entropy(cache, engine, fixed_entropy()).expect("runtime");
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        crate::StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    runtime.set_projects(BTreeSet::new());
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectNonEmptyDirectory),
    );
    let now = Instant::now();
    runtime.pump(now).expect("baseline pump");
    assert!(runtime.reconciled.is_some(), "case=baseline reconciled");
    let offered = lattice_app_package::InventoryRequest::of(&[id]);
    assert_eq!(
        runtime
            .packages
            .core_mut()
            .inventory(lattice_link_contract::NodeId::from_bytes([9; 32]), &offered,),
        lattice_app_package::InventoryResponse::Ok,
        "case=inventory off"
    );
    runtime
        .pump(now + Duration::from_millis(1))
        .expect("failing pump");
    assert!(runtime.reconcile_retry.at.is_some(), "case=deferred");
    let empty = lattice_app_package::InventoryRequest::of(&[]);
    assert_eq!(
        runtime
            .packages
            .core_mut()
            .inventory(lattice_link_contract::NodeId::from_bytes([9; 32]), &empty,),
        lattice_app_package::InventoryResponse::Ok,
        "case=inventory reverted"
    );
    runtime
        .pump(now + Duration::from_secs(2))
        .expect("revert pump");
    assert!(
        runtime.reconcile_retry.at.is_none(),
        "case=reverted inventory clears retry"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), runtime.ready())
            .await
            .is_err(),
        "case=ready stays pending after revert"
    );
}

#[test]
fn close_retry_respects_the_backoff_deadline() {
    let mut runtime = pane_runtime();
    let iid = runtime
        .apps
        .host_mut()
        .create_pane_instance("dev.lattice.pane", PROJECT, [12; 16], NonZeroU64::MIN)
        .expect("created");
    re_register(
        &mut runtime,
        2,
        instances_registry_v1().with_stream_validator(RejectEmptyDirectory),
    );
    assert_eq!(
        runtime.apps.host_mut().begin_pane_close(iid.as_str()),
        Ok(iid.clone())
    );
    assert!(runtime.apps.host_mut().finish_close(&iid).is_err());
    let now = Instant::now();
    runtime.close_retry.defer(now);
    let deadline = runtime.close_retry.at;
    assert!(deadline.is_some(), "case=deadline set");
    re_register(&mut runtime, 3, instances_registry_v1());
    runtime.pump(now).expect("blocked pump");
    assert_eq!(
        runtime.close_retry.at, deadline,
        "case=blocked retry keeps deadline"
    );
    assert!(
        runtime.apps.host().has_pending_closes(),
        "case=not retried before deadline"
    );
    assert!(
        runtime.apps.host().instance_status(iid.as_str()).is_some(),
        "case=slot kept"
    );
    runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert!(!runtime.apps.host().has_pending_closes(), "case=retried");
    assert!(
        runtime.apps.host().instance_status(iid.as_str()).is_none(),
        "case=removed"
    );
    assert!(runtime.close_retry.at.is_none(), "case=cleared");
}
