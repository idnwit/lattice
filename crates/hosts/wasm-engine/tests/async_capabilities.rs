//! 1.3.0 async runner engine integration tests over checked-in fixture
//! components.

#![allow(missing_docs)]
#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use lattice_wasm_engine::{
    AsyncRunnerGrants, AsyncRunnerInstance, AsyncWasmEngine, CompiledAsyncRunner, EngineLimits,
    ProcessHost, UnavailableAsyncFsHost, UnavailableAsyncNetHost, UnavailableProcessHost,
    ViewerGrants, ViewerHost, WasmEngineError,
};
use lattice_wasm_runtime::{
    MAX_SETTINGS_SNAPSHOT_BYTES, PackageVersion, ProcRef, ProcessError, ProcessEvent, RenderEnv,
    RunnerStage, Signal, Size, WasmRuntimeError,
};

const ASYNC_RUNNER: &[u8] = include_bytes!("../fixtures/bin/async-runner.component.wasm");
const SYNC_RUNNER_1_0: &[u8] = include_bytes!("../fixtures/bin/runner.component.wasm");
const IMPORTED_1_0: &[u8] = include_bytes!("../fixtures/bin/imported.component.wasm");
const FS_READ_RUNNER_1_2: &[u8] = include_bytes!("../fixtures/bin/fs-runner.component.wasm");
const ASYNC_PROCESS_RUNNER: &[u8] =
    include_bytes!("../fixtures/bin/async-process-runner.component.wasm");
const V1_3_WASI_RUNNER: &[u8] = include_bytes!("../fixtures/bin/v1-3-wasi-runner.component.wasm");
const V1_3_VIEWER: &[u8] = include_bytes!("../fixtures/bin/v1-3-viewer.component.wasm");

fn engine() -> AsyncWasmEngine {
    AsyncWasmEngine::new(EngineLimits::default()).expect("async engine")
}

fn compiled(engine: &AsyncWasmEngine) -> CompiledAsyncRunner {
    engine
        .compile_runner_v1_3(ASYNC_RUNNER, AsyncRunnerGrants::fs().with_net())
        .expect("compiles")
}

async fn fresh(compiled: &CompiledAsyncRunner) -> AsyncRunnerInstance {
    compiled
        .instantiate(
            UnavailableProcessHost,
            UnavailableAsyncFsHost,
            UnavailableAsyncNetHost,
        )
        .await
        .expect("instantiates")
}

async fn started(compiled: &CompiledAsyncRunner) -> AsyncRunnerInstance {
    let mut instance = fresh(compiled).await;
    instance.init(b"").await.expect("init");
    instance.state().await.expect("state");
    instance.start_transaction_succeeded().expect("start tx");
    instance
}

#[tokio::test]
async fn async_runner_compiles_and_runs_basic_exports() {
    let engine = engine();
    let compiled = compiled(&engine);
    assert!(compiled.grants().allows_fs());
    assert!(compiled.grants().allows_net());
    let mut instance = fresh(&compiled).await;
    instance.init(b"").await.expect("init");
    assert_eq!(
        instance.state().await.expect("state"),
        vec![
            3, 12, 97, 115, 121, 110, 99, 45, 114, 117, 110, 110, 101, 114
        ]
    );
    instance.start_transaction_succeeded().expect("start tx");
    let query = instance.query("counter", b"").await.expect("query");
    assert_eq!(query, b"0");
    instance.state().await.expect("post query state");
    instance.finish_query_transaction().expect("finish query");
}

#[tokio::test]
async fn ungranted_async_imports_fail_closed() {
    let engine = engine();
    let error = engine
        .compile_runner_v1_3(ASYNC_RUNNER, AsyncRunnerGrants::none())
        .expect_err("ungranted import rejects");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { .. }),
        "{error:?}"
    );
}

#[test]
fn sync_1_0_runner_is_rejected_by_the_async_world_inspection() {
    let engine = engine();
    let error = engine
        .compile_runner_v1_3(SYNC_RUNNER_1_0, AsyncRunnerGrants::all())
        .expect_err("sync exports do not satisfy async runner world");
    assert!(
        matches!(error, WasmEngineError::WrongWorld { .. }),
        "{error:?}"
    );
}

#[test]
fn async_runner_grants_derive_from_manifest_facts() {
    let grants = AsyncRunnerGrants::from_manifest(1, 3, 1, 1, 1, true);
    assert!(grants.allows_process());
    assert!(grants.allows_fs());
    assert!(grants.allows_net());
    let none = AsyncRunnerGrants::from_manifest(1, 3, 0, 0, 0, true);
    assert!(!none.allows_process());
    assert!(!none.allows_fs());
    assert!(!none.allows_net());
    let legacy = AsyncRunnerGrants::from_manifest(1, 2, 1, 1, 1, true);
    assert!(!legacy.allows_fs());
}

#[tokio::test]
async fn async_runner_methods_cover_load_replay_delta_events_and_hooks() {
    let engine = engine();
    let compiled = compiled(&engine);
    assert_eq!(engine.limits(), EngineLimits::default());
    let _ = AsyncRunnerGrants::net();
    let _ = AsyncRunnerGrants::none().with_process().with_fs();
    let _ = AsyncRunnerGrants::from_version(PackageVersion::new(1, 3, 0), 1, 1, 1, true);
    let _: Option<lattice_wasm_engine::async_host::HostFile> = None;
    let _: Option<lattice_wasm_engine::async_host::HostTcpStream> = None;

    let mut loaded = fresh(&compiled).await;
    assert_eq!(loaded.stage(), RunnerStage::Created);
    assert!(!loaded.take_finish_committed());
    loaded
        .load(&[
            3, 12, 97, 115, 121, 110, 99, 45, 114, 117, 110, 110, 101, 114,
        ])
        .await
        .expect("load succeeds");
    loaded.state().await.expect("post-load state");
    loaded.start_transaction_succeeded().expect("recovery tx");

    let mut replay = fresh(&compiled).await;
    replay.init_replay(b"").await.expect("replay init succeeds");

    let mut failed_start = fresh(&compiled).await;
    failed_start.init(b"").await.expect("init");
    failed_start.state().await.expect("state");
    failed_start
        .start_transaction_failed()
        .expect("start failure hook");

    let mut intent = started(&compiled).await;
    intent.intent("nop", b"").await.expect("intent");
    intent.state().await.expect("post-intent state");
    let delta = intent.state_delta().await.expect("state delta");
    assert!(delta.is_empty());
    intent.abort_intent_transaction().expect("abort intent");
    let mut intent = started(&compiled).await;
    intent.intent("nop", b"").await.expect("intent");
    intent.state().await.expect("post-intent state");
    intent.finish_intent_transaction().expect("finish intent");

    let mut event = started(&compiled).await;
    event
        .process_event(&ProcessEvent::Gap)
        .await
        .expect("event");
    event.state().await.expect("post-event state");
    event
        .abort_process_event_transaction()
        .expect("abort event");
    let mut event = started(&compiled).await;
    event
        .process_event(&ProcessEvent::Gap)
        .await
        .expect("event");
    event.state().await.expect("post-event state");
    event
        .finish_process_event_transaction()
        .expect("finish event");

    let mut query = started(&compiled).await;
    query.query("counter", b"").await.expect("query");
    query.state().await.expect("post-query state");
    query.abort_query_transaction().expect("abort query");
}

#[test]
fn async_inspection_rejects_unknown_and_legacy_capability_imports_fail_closed() {
    let engine = engine();
    let error = engine
        .compile_runner_v1_3(IMPORTED_1_0, AsyncRunnerGrants::all())
        .expect_err("unknown import rejects");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { ref name } if name == "evil"),
        "{error:?}"
    );
    let error = engine
        .compile_runner_v1_3(FS_READ_RUNNER_1_2, AsyncRunnerGrants::all())
        .expect_err("1.2 legacy interface is not a 1.3 import");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { .. }),
        "{error:?}"
    );
}

#[tokio::test]
async fn guest_spawn_cancel_returns_none() {
    let engine = engine();
    let compiled = compiled(&engine);
    let mut instance = started(&compiled).await;
    let response = instance.query("spawn_cancel", b"").await.expect("query");
    assert_eq!(response, b"cancelled");
    instance.state().await.expect("post-query state");
    instance.finish_query_transaction().expect("finish query");
}

#[tokio::test]
async fn async_process_import_requires_grant_and_calls_host() {
    let engine = engine();
    let error = engine
        .compile_runner_v1_3(ASYNC_PROCESS_RUNNER, AsyncRunnerGrants::fs().with_net())
        .expect_err("process grant is required");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { .. }),
        "{error:?}"
    );
    let compiled = engine
        .compile_runner_v1_3(ASYNC_PROCESS_RUNNER, AsyncRunnerGrants::all())
        .expect("process import compiles with grant");
    let host = RecordingProcessHost;
    let mut instance = compiled
        .instantiate(host, UnavailableAsyncFsHost, UnavailableAsyncNetHost)
        .await
        .expect("instantiates");
    instance.init(b"").await.expect("init");
    instance.state().await.expect("state");
    instance.start_transaction_succeeded().expect("start tx");
    instance.intent("spawn", b"").await.expect("spawn intent");
    instance.state().await.expect("post-intent state");
    instance.finish_intent_transaction().expect("finish intent");
    let response = instance.query("proc", b"").await.expect("query");
    assert_eq!(response, b"7:3");
    instance.state().await.expect("post-query state");
    instance.finish_query_transaction().expect("finish query");
}

struct RecordingProcessHost;

impl ProcessHost for RecordingProcessHost {
    fn spawn(&mut self, _template: &str, _size: Size) -> Result<ProcRef, ProcessError> {
        Ok(ProcRef::try_new(7, 3).expect("valid proc ref"))
    }

    fn write(&mut self, _proc: ProcRef, _bytes: &[u8]) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn resize(&mut self, _proc: ProcRef, _size: Size) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn signal(&mut self, _proc: ProcRef, _signal: Signal) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }
}

#[test]
fn async_inspection_rejects_v1_3_wasi_import() {
    let engine = engine();
    let error = engine
        .compile_runner_v1_3(V1_3_WASI_RUNNER, AsyncRunnerGrants::all())
        .expect_err("WASI import rejects");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { ref name } if name.contains("wasi")),
        "{error:?}"
    );
}

struct FakeViewerHost {
    snapshot: Vec<u8>,
}

impl ViewerHost for FakeViewerHost {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.snapshot.clone()
    }

    fn effect(&mut self, _method: &str, _payload: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<(), String> {
        Ok(())
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        if snapshot == self.snapshot || snapshot.len() > MAX_SETTINGS_SNAPSHOT_BYTES {
            return false;
        }
        self.snapshot = snapshot;
        true
    }
}

fn viewer_env() -> RenderEnv {
    RenderEnv {
        instance: "0123456789abcdef0123456789abcdef".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    }
}

#[test]
fn v1_3_viewer_compiles_on_async_engine_with_grants_fail_closed() {
    let engine = engine();
    let error = engine
        .compile_viewer_v1_3(V1_3_VIEWER, ViewerGrants::none())
        .expect_err("ungranted settings-host import rejects");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let compiled = engine
        .compile_viewer_v1_3(V1_3_VIEWER, ViewerGrants::all())
        .expect("1.3 viewer compiles");
    assert!(compiled.grants().allows_settings());
    let error = engine
        .compile_viewer_v1_3(ASYNC_RUNNER, ViewerGrants::all())
        .expect_err("runner component is not a viewer");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");

    let mut instance = compiled
        .instantiate(FakeViewerHost { snapshot: vec![0] })
        .expect("1.3 viewer instantiates");
    assert!(!instance.is_dead());
    assert!(!instance.initial_load_completed());
    assert!(!instance.query_pending());
    assert_eq!(instance.pending_query_method(), None);
    assert_eq!(instance.pending_query(), None);
    instance.load(b"state").expect("load succeeds");
    assert!(instance.initial_load_completed());
    instance
        .settings_changed()
        .expect("settings-changed succeeds");
    assert_eq!(
        instance.render(&viewer_env()).expect("render succeeds"),
        b"tree:0123456789abcdef0123456789abcdef"
    );
    let actions = instance.handle(b"event").expect("handle succeeds");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method, "echo");
    assert!(instance.replace_settings_snapshot(vec![1]));
    assert_eq!(
        instance.query_result("none", None),
        Err(WasmEngineError::Contract(
            WasmRuntimeError::QueryResultMismatch
        ))
    );
    assert!(!instance.is_dead());
}
