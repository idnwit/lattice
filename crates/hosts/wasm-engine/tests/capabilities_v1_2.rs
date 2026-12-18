//! 1.2.0 read-only filesystem capability tests over checked-in fixture
//! components and deterministic fake host ports.

#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use lattice_wasm_engine::{
    EngineLimits, FsReadHost, ProcessHost, ProcessTransactionMode, RunnerGrants,
    RunnerInstanceV1_2, UnavailableFsReadHost, UnavailableProcessHost, ViewerGrants, ViewerHost,
    WasmEngine, WasmEngineError,
};
use lattice_wasm_runtime::{
    DirListing, EntryKind, FsEntry, FsError, MAX_SETTINGS_SNAPSHOT_BYTES, PackageVersion,
    ProcOutput, ProcRef, ProcessError, ProcessEvent, RenderEnv, RunnerStage, TEXT_READ_MAX_BYTES,
};

const FS_RUNNER: &[u8] = include_bytes!("../fixtures/bin/fs-runner.component.wasm");
const FS_PROCESS_RUNNER: &[u8] = include_bytes!("../fixtures/bin/fs-process-runner.component.wasm");
const FS_VIEWER_IMPORT: &[u8] = include_bytes!("../fixtures/bin/fs-viewer-import.component.wasm");
const FS_MISTYPED_RUNNER: &[u8] =
    include_bytes!("../fixtures/bin/fs-mistyped-runner.component.wasm");
const V1_2_VIEWER: &[u8] = include_bytes!("../fixtures/bin/v1-2-viewer.component.wasm");
const WASI_VIEWER_1_1: &[u8] = include_bytes!("../fixtures/bin/v1-1-wasi-viewer.component.wasm");
const RUNNER_1_0: &[u8] = include_bytes!("../fixtures/bin/runner.component.wasm");

#[derive(Clone, Debug, PartialEq, Eq)]
enum FsCall {
    ReadDir(String),
    Stat(String),
    ReadText(String),
}

struct FakeFsHost {
    tx: SyncSender<FsCall>,
    text: Result<String, FsError>,
    listing: Result<DirListing, FsError>,
    entry: Result<FsEntry, FsError>,
}

impl FakeFsHost {
    fn new() -> (Self, Receiver<FsCall>) {
        let (tx, rx) = sync_channel(64);
        let entry = FsEntry::try_new(
            "a.txt".to_owned(),
            EntryKind::File,
            2,
            3,
            Some("etag".to_owned()),
        )
        .expect("valid entry");
        let listing = DirListing::try_new(vec![entry.clone()], false).expect("valid listing");
        (
            Self {
                tx,
                text: Ok("hello".to_owned()),
                listing: Ok(listing),
                entry: Ok(entry),
            },
            rx,
        )
    }

    fn send(&self, call: FsCall) {
        self.tx.try_send(call).expect("test receiver drains calls");
    }
}

impl FsReadHost for FakeFsHost {
    fn read_dir(&mut self, path: &lattice_wasm_runtime::RelPath) -> Result<DirListing, FsError> {
        self.send(FsCall::ReadDir(path.as_str().to_owned()));
        self.listing.clone()
    }

    fn stat(&mut self, path: &lattice_wasm_runtime::RelPath) -> Result<FsEntry, FsError> {
        self.send(FsCall::Stat(path.as_str().to_owned()));
        self.entry.clone()
    }

    fn read_text(&mut self, path: &lattice_wasm_runtime::RelPath) -> Result<String, FsError> {
        self.send(FsCall::ReadText(path.as_str().to_owned()));
        self.text.clone()
    }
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

fn engine() -> WasmEngine {
    WasmEngine::new(EngineLimits::default()).expect("engine with default limits")
}

fn env() -> RenderEnv {
    RenderEnv {
        instance: "0123456789abcdef0123456789abcdef".to_owned(),
        project: None,
        focused_instance: None,
        focused_project: None,
    }
}

fn new_runner(engine: &WasmEngine, host: FakeFsHost) -> (RunnerInstanceV1_2, Receiver<FsCall>) {
    let compiled = engine
        .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read())
        .expect("1.2 runner fixture compiles");
    assert!(compiled.grants().allows_fs_read());
    let (tx, rx) = sync_channel(64);
    let host = FakeFsHost { tx, ..host };
    let mut instance = compiled
        .instantiate(UnavailableProcessHost, host)
        .expect("1.2 runner instantiates");
    instance.init(b"").expect("init succeeds");
    assert_eq!(instance.state().expect("state succeeds"), vec![0]);
    instance
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    (instance, rx)
}

fn close_intent(instance: &mut RunnerInstanceV1_2) {
    instance.state().expect("post-intent state succeeds");
    instance
        .finish_intent_transaction()
        .expect("intent boundary closes");
}

#[test]
fn fs_runner_routes_reads_and_maps_typed_errors() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine, FakeFsHost::new().0);
    instance
        .intent("read_text", b"src/a.txt")
        .expect("allowed fs read succeeds");
    close_intent(&mut instance);
    assert_eq!(
        rx.try_recv().expect("read_text routed"),
        FsCall::ReadText("src/a.txt".to_owned())
    );
    assert_eq!(
        instance
            .query("read_dir", b"src")
            .expect("query read_dir succeeds"),
        b"ok:a.txt:file|false"
    );
    instance.state().expect("post-query state");
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(
        rx.try_recv().expect("read_dir routed"),
        FsCall::ReadDir("src".to_owned())
    );
    assert_eq!(
        instance
            .query("stat", b"src/a.txt")
            .expect("query stat succeeds"),
        b"ok:a.txt|file|2|3|etag"
    );
    instance.state().expect("post-query state");
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(
        rx.try_recv().expect("stat routed"),
        FsCall::Stat("src/a.txt".to_owned())
    );
    for (error, token) in [
        (FsError::NotFound, "not-found"),
        (FsError::Denied, "denied"),
        (FsError::TooLarge, "too-large"),
        (FsError::Io, "io"),
    ] {
        let mut host = FakeFsHost::new().0;
        host.text = Err(error);
        let (mut instance, rx) = new_runner(&engine, host);
        let error = instance
            .intent("read_text", b"x")
            .expect_err("host error surfaces as guest error");
        assert_eq!(
            error,
            WasmEngineError::AppError(token.to_owned()),
            "case={token}"
        );
        assert!(matches!(rx.try_recv(), Ok(FsCall::ReadText(_))));
        close_intent(&mut instance);
    }
}

#[test]
fn fs_runner_maps_denial_and_oversized_text_result() {
    let engine = engine();
    let (mut host, _rx) = FakeFsHost::new();
    host.text = Ok("x".repeat(TEXT_READ_MAX_BYTES + 1));
    let (mut instance, rx) = new_runner(&engine, host);
    assert_eq!(
        instance
            .query("read_text", b"x")
            .expect("oversized host text is mapped, not trapped"),
        b"err:too-large"
    );
    instance.state().expect("post-query state");
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(rx.try_recv(), Ok(FsCall::ReadText("x".to_owned())));

    let (mut host, _rx) = FakeFsHost::new();
    host.listing = Err(FsError::Denied);
    let (mut instance, _rx) = new_runner(&engine, host);
    assert_eq!(
        instance
            .query("read_dir", b"secret")
            .expect("denial maps to typed error"),
        b"err:denied"
    );
    instance.state().expect("post-query state");
    instance
        .finish_query_transaction()
        .expect("query boundary closes");

    let compiled = engine
        .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read())
        .expect("compiles");
    let mut instance = compiled
        .instantiate(UnavailableProcessHost, UnavailableFsReadHost)
        .expect("instantiates");
    instance.init(b"").expect("init");
    instance.state().expect("state");
    instance
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    assert_eq!(
        instance.intent("read_text", b"x"),
        Err(WasmEngineError::AppError("denied".to_owned()))
    );
    instance.state().expect("post-error state");
    instance
        .finish_intent_transaction()
        .expect("intent boundary closes");
}

#[expect(
    clippy::too_many_lines,
    reason = "one scripted walk covers allowed and denied call stages"
)]
#[test]
fn fs_host_calls_are_allowed_in_load_intent_event_and_query_only() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine, FakeFsHost::new().0);
    instance
        .process_event(&ProcessEvent::Output(
            ProcOutput::try_new(ProcRef::try_new(1, 1).expect("proc"), b"read".to_vec())
                .expect("output"),
        ))
        .expect("process-event fs read succeeds");
    instance.state().expect("post-event state");
    instance
        .finish_process_event_transaction()
        .expect("event boundary closes");
    assert_eq!(
        rx.try_recv().expect("process_event read routed"),
        FsCall::ReadText("x".to_owned())
    );

    let compiled = engine
        .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read())
        .expect("compiles");
    let (host, rx) = FakeFsHost::new();
    let mut instance = compiled
        .instantiate(UnavailableProcessHost, host)
        .expect("instantiates");
    instance.load(b"read").expect("load fs read succeeds");
    assert_eq!(
        rx.try_recv().expect("load read routed"),
        FsCall::ReadText("x".to_owned())
    );

    let (mut instance, rx) = new_runner(&engine, FakeFsHost::new().0);
    instance
        .intent("state_fs", b"")
        .expect("intent enables state fs call");
    assert_eq!(instance.state().expect("state denies fs call"), b"denied");
    instance
        .finish_intent_transaction()
        .expect("intent boundary closes");
    assert!(
        rx.try_recv().is_err(),
        "state call never reaches the FS port"
    );

    let compiled = engine
        .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read())
        .expect("compiles");
    let (host, rx) = FakeFsHost::new();
    let mut instance = compiled
        .instantiate(UnavailableProcessHost, host)
        .expect("instantiates");
    instance.load(b"delta_fs").expect("load start succeeds");
    instance.state().expect("post-load state");
    instance
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    instance.intent("noop", b"").expect("intent succeeds");
    instance.state().expect("post-intent state");
    assert_eq!(
        instance.state_delta().expect("state-delta denies fs call"),
        b"denied"
    );
    instance
        .finish_intent_transaction()
        .expect("intent boundary closes");
    assert!(
        rx.try_recv().is_err(),
        "state-delta call never reaches the FS port"
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "table-driven negative import cases read best together"
)]
#[test]
fn v1_2_grants_and_import_inspection_fail_closed() {
    let engine = engine();
    for grants in [RunnerGrants::none(), RunnerGrants::process()] {
        let error = engine
            .compile_runner_v1_2(FS_RUNNER, grants)
            .expect_err("ungranted fs-host import must reject");
        assert_eq!(
            error.code(),
            "wasm_engine.forbidden_import",
            "grants={grants:?}"
        );
    }
    assert!(
        engine
            .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read())
            .is_ok()
    );
    assert!(
        engine
            .compile_runner_v1_2(FS_RUNNER, RunnerGrants::fs_read().with_process())
            .is_ok()
    );
    let error = engine
        .compile_viewer_v1_2(FS_VIEWER_IMPORT, ViewerGrants::all())
        .expect_err("viewer importing fs-host must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    assert!(
        matches!(&error, WasmEngineError::ForbiddenImport { name } if name.contains("fs-host")),
        "case=viewer-fs-import error={error:?}"
    );
    let error = engine
        .compile_viewer_v1_2(FS_RUNNER, ViewerGrants::all())
        .expect_err("runner component as viewer must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner_v1_2(V1_2_VIEWER, RunnerGrants::fs_read().with_process())
        .expect_err("viewer interface imports in runner must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner_v1_2(FS_MISTYPED_RUNNER, RunnerGrants::fs_read())
        .expect_err("mistyped fs-host signature must reject");
    assert_eq!(error.code(), "wasm_engine.wrong_world");
    assert!(
        matches!(
            &error,
            WasmEngineError::WrongWorld { detail, .. } if detail.contains("capability import")
        ),
        "case=mistyped-fs-import error={error:?}"
    );
    let error = engine
        .compile_runner_v1_2(WASI_VIEWER_1_1, RunnerGrants::fs_read().with_process())
        .expect_err("WASI import must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    assert!(
        matches!(&error, WasmEngineError::ForbiddenImport { name } if name.contains("wasi")),
        "case=wasi error={error:?}"
    );
    let error = engine
        .compile_runner_v1_2(RUNNER_1_0, RunnerGrants::none())
        .expect_err("1.0 runner lacks 1.2 required exports");
    assert_eq!(error.code(), "wasm_engine.wrong_world");
    let error = engine
        .compile_runner_v1_2(FS_RUNNER, RunnerGrants::none())
        .expect_err("1.0 compile path rejects 1.2 component");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner(FS_RUNNER)
        .expect_err("1.0 compile path rejects 1.2 imports");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
}

#[test]
fn v1_2_viewer_compiles_and_instantiates_with_viewer_grants() {
    let engine = engine();
    let error = engine
        .compile_viewer_v1_2(V1_2_VIEWER, ViewerGrants::none())
        .expect_err("ungranted settings import must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_viewer_v1_2(V1_2_VIEWER, ViewerGrants::from_manifest(1, 2, 0, 1, true))
        .expect_err("undeclared settings import must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let compiled = engine
        .compile_viewer_v1_2(V1_2_VIEWER, ViewerGrants::from_manifest(1, 2, 1, 0, true))
        .expect("1.2 viewer compiles when settings declared");
    assert!(compiled.grants().allows_settings());
    assert!(!compiled.grants().allows_query());
    let mut instance = compiled
        .instantiate(FakeViewerHost { snapshot: vec![0] })
        .expect("1.2 viewer instantiates");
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
        instance.render(&env()).expect("render succeeds"),
        b"tree:0123456789abcdef0123456789abcdef"
    );
    let actions = instance.handle(b"event").expect("handle succeeds");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method, "echo");
    assert!(instance.replace_settings_snapshot(vec![1]));
    assert_eq!(
        instance.query_result("none", None),
        Err(WasmEngineError::Contract(
            lattice_wasm_runtime::WasmRuntimeError::QueryResultMismatch
        ))
    );
    assert!(!instance.is_dead());
}

#[test]
fn wr_68_fs_read_grant_needs_trust_api_1_2_and_resources() {
    assert!(
        !RunnerGrants::from_manifest_with_fs(1, 1, 0, 1, true).allows_fs_read(),
        "case=api-1_1"
    );
    assert!(
        !RunnerGrants::from_manifest_with_fs(1, 2, 0, 0, true).allows_fs_read(),
        "case=no-resources"
    );
    assert!(
        !RunnerGrants::from_manifest_with_fs(1, 2, 0, 1, false).allows_fs_read(),
        "case=untrusted"
    );
    assert!(
        !RunnerGrants::from_manifest_with_fs(2, 0, 0, 1, true).allows_fs_read(),
        "case=api-2"
    );
    let granted = RunnerGrants::from_manifest_with_fs(1, 2, 1, 1, true);
    assert!(granted.allows_fs_read());
    assert!(granted.allows_process());
    let fs_only = RunnerGrants::from_manifest_with_fs(1, 2, 0, 1, true);
    assert!(fs_only.allows_fs_read());
    assert!(!fs_only.allows_process());
    assert!(
        RunnerGrants::from_version_with_fs(PackageVersion::new(1, 2, 0), 0, 2, true)
            .allows_fs_read()
    );
    assert!(!RunnerGrants::from_version(PackageVersion::new(1, 2, 0), 0, true).allows_fs_read());
    assert!(RunnerGrants::fs_read().allows_fs_read());
    assert!(!RunnerGrants::none().allows_fs_read());
    assert!(RunnerGrants::none().with_fs_read().allows_fs_read());
}

#[test]
fn fs_runner_query_keeps_state_and_order_boundaries() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine, FakeFsHost::new().0);
    assert_eq!(
        instance.query("read_text", b"x").expect("query succeeds"),
        b"hello"
    );
    assert_eq!(instance.state().expect("post-query state"), vec![0]);
    assert_eq!(
        instance.state_delta(),
        Err(WasmEngineError::Contract(
            lattice_wasm_runtime::WasmRuntimeError::RunnerIntentTransactionIncomplete
        ))
    );
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(instance.stage(), RunnerStage::Ready);
    assert_eq!(
        instance.query("fail", b""),
        Err(WasmEngineError::AppError("query failed".to_owned()))
    );
    instance.state().expect("post-error query state");
    instance
        .finish_query_transaction()
        .expect("error query boundary closes");
    assert_eq!(
        instance.query("big", b""),
        Err(WasmEngineError::InvalidEncoding)
    );
    assert!(instance.is_dead());
    assert!(matches!(rx.try_recv(), Ok(FsCall::ReadText(_))));
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProcCall {
    Spawn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProcEventRec {
    Begin(ProcessTransactionMode),
    Commit(Vec<ProcCall>),
    Abort(Vec<ProcCall>),
}

struct FakeProcessHost {
    tx: SyncSender<ProcEventRec>,
    pending: Vec<ProcCall>,
}

impl FakeProcessHost {
    fn new() -> (Self, Receiver<ProcEventRec>) {
        let (tx, rx) = sync_channel(64);
        (
            Self {
                tx,
                pending: Vec::new(),
            },
            rx,
        )
    }

    fn send(&self, event: ProcEventRec) {
        self.tx.try_send(event).expect("test receiver drains calls");
    }
}

impl ProcessHost for FakeProcessHost {
    fn begin_transaction(&mut self, mode: ProcessTransactionMode) {
        self.pending.clear();
        self.send(ProcEventRec::Begin(mode));
    }

    fn spawn(
        &mut self,
        _template: &str,
        _size: lattice_wasm_runtime::Size,
    ) -> Result<ProcRef, ProcessError> {
        self.pending.push(ProcCall::Spawn);
        ProcRef::try_new(7, 1).map_err(|_| ProcessError::SpawnFailed)
    }

    fn write(&mut self, _proc: ProcRef, _bytes: &[u8]) -> Result<(), ProcessError> {
        Ok(())
    }

    fn resize(
        &mut self,
        _proc: ProcRef,
        _size: lattice_wasm_runtime::Size,
    ) -> Result<(), ProcessError> {
        Ok(())
    }

    fn signal(
        &mut self,
        _proc: ProcRef,
        _signal: lattice_wasm_runtime::Signal,
    ) -> Result<(), ProcessError> {
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        Ok(())
    }

    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        let calls = std::mem::take(&mut self.pending);
        self.send(ProcEventRec::Commit(calls));
        Ok(())
    }

    fn abort_transaction(&mut self) {
        let calls = std::mem::take(&mut self.pending);
        self.send(ProcEventRec::Abort(calls));
    }
}

#[test]
fn invalid_rel_paths_are_denied_without_calling_the_fs_port() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine, FakeFsHost::new().0);
    for bad in [
        b"../x".as_slice(),
        b"/abs".as_slice(),
        b"a/../b".as_slice(),
        b"a//b".as_slice(),
        b"a\0b".as_slice(),
    ] {
        let error = instance
            .intent("read_text", bad)
            .expect_err("invalid rel path must deny");
        assert_eq!(
            error,
            WasmEngineError::AppError("denied".to_owned()),
            "case={bad:?}"
        );
        close_intent(&mut instance);
    }
    assert!(
        rx.try_recv().is_err(),
        "invalid paths never reach the FS port"
    );
}

#[test]
fn v1_2_query_discards_process_effects_but_runs_fs_reads() {
    let engine = engine();
    let compiled = engine
        .compile_runner_v1_2(FS_PROCESS_RUNNER, RunnerGrants::fs_read().with_process())
        .expect("fs+process runner compiles");
    let (process_host, process_rx) = FakeProcessHost::new();
    let (fs_host, fs_rx) = FakeFsHost::new();
    let mut instance = compiled
        .instantiate(process_host, fs_host)
        .expect("instantiates");
    instance.init(b"").expect("init");
    assert_eq!(instance.state().expect("state"), vec![0]);
    instance
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    while process_rx.try_recv().is_ok() {}
    assert_eq!(
        instance
            .query("call_both", b"")
            .expect("query with process and fs calls succeeds"),
        b"hello:discarded"
    );
    assert_eq!(
        instance.state().expect("post-query state"),
        vec![0],
        "query never mutates state"
    );
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(
        fs_rx.try_recv().expect("fs read executed directly"),
        FsCall::ReadText("x".to_owned())
    );
    let events: Vec<ProcEventRec> = process_rx.try_iter().collect();
    assert_eq!(
        events,
        vec![
            ProcEventRec::Begin(ProcessTransactionMode::Discard),
            ProcEventRec::Abort(vec![ProcCall::Spawn]),
        ],
        "query discards process effects without commit"
    );
}
