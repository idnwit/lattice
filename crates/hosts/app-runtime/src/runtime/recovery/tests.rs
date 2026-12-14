//! Restore semantics tests: pre-slot failures stay pending and retry, the
//! directory bound keeps the remaining fact, and reconcile errors defer.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use lattice_app_host::{
    AppHostError, AppPackage, CreationFact, InstancePhase, ProjectId, RunnerDriver, RunnerFactory,
};
use lattice_app_package::{InstanceMode, PackageId};
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Node, Registry, StreamValidator, encode_node};
use lattice_wasm_engine::{EngineLimits, WasmEngine, WasmEngineError};
use lattice_workspace::{IDIR_MAX_INSTANCES, INSTANCES_STREAM, InstanceId, instances_registry_v1};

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
    assert!(runtime.retry_at.is_some(), "case=deferred retry");
    re_register(&mut runtime, 3, instances_registry_v1());
    let pump = runtime
        .pump(now + Duration::from_secs(2))
        .expect("retry pump");
    assert!(
        pump.reconciled.iter().all(|(_, outcome)| outcome.is_ok()),
        "case=retry succeeds"
    );
    assert!(runtime.reconciled.is_some(), "case=marked reconciled");
    let _ = dir;
}
