//! 1.1.0 engine capability tests over checked-in fixture components and
//! deterministic fake host ports.

#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use lattice_wasm_engine::{
    EngineLimits, ProcessHost, ProcessTransactionMode, RunnerGrants, RunnerInstanceV1_1,
    ViewerGrants, ViewerHost, ViewerInstanceV1_1, WasmEngine, WasmEngineError,
};
use lattice_wasm_runtime::{
    ExitStatus, MAX_INTENT_BYTES, MAX_SETTINGS_SNAPSHOT_BYTES, PackageVersion, ProcExit,
    ProcOutput, ProcRef, ProcessError, ProcessEvent, RenderEnv, RunnerStage, Size,
    WasmRuntimeError, validate_query_response,
};

const ADDITIVE_VIEWER: &[u8] = include_bytes!("../fixtures/bin/additive-viewer.component.wasm");
const CAPABILITY_RUNNER: &[u8] = include_bytes!("../fixtures/bin/capability-runner.component.wasm");
const VIEWER_1_0: &[u8] = include_bytes!("../fixtures/bin/viewer.component.wasm");
const RUNNER_1_0: &[u8] = include_bytes!("../fixtures/bin/runner.component.wasm");
const IMPORTED_1_0: &[u8] = include_bytes!("../fixtures/bin/imported.component.wasm");
const WASI_VIEWER_1_1: &[u8] = include_bytes!("../fixtures/bin/v1-1-wasi-viewer.component.wasm");
const UNKNOWN_VIEWER_1_1: &[u8] =
    include_bytes!("../fixtures/bin/v1-1-unknown-viewer.component.wasm");
const MISTYPED_VIEWER_1_1: &[u8] =
    include_bytes!("../fixtures/bin/v1-1-mistyped-viewer.component.wasm");

#[derive(Clone, Debug, PartialEq, Eq)]
enum ViewerCall {
    SettingsSnapshot,
    ReplaceSnapshot(Vec<u8>),
    Effect { method: String, payload: Vec<u8> },
    Query { method: String, payload: Vec<u8> },
}

struct FakeViewerHost {
    tx: SyncSender<ViewerCall>,
    snapshot: Vec<u8>,
    effect_error: Option<String>,
    query_error: Option<String>,
    snapshot_oversize: bool,
}

impl FakeViewerHost {
    fn new() -> (Self, Receiver<ViewerCall>) {
        let (tx, rx) = sync_channel(64);
        (
            Self {
                tx,
                snapshot: vec![0],
                effect_error: None,
                query_error: None,
                snapshot_oversize: false,
            },
            rx,
        )
    }

    fn send(&self, call: ViewerCall) {
        self.tx.try_send(call).expect("test receiver drains calls");
    }
}

impl ViewerHost for FakeViewerHost {
    fn settings_snapshot(&mut self) -> Vec<u8> {
        self.send(ViewerCall::SettingsSnapshot);
        if self.snapshot_oversize {
            vec![0; MAX_SETTINGS_SNAPSHOT_BYTES + 1]
        } else {
            self.snapshot.clone()
        }
    }

    fn effect(&mut self, method: &str, payload: &[u8]) -> Result<(), String> {
        self.send(ViewerCall::Effect {
            method: method.to_owned(),
            payload: payload.to_vec(),
        });
        match &self.effect_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<(), String> {
        self.send(ViewerCall::Query {
            method: method.to_owned(),
            payload: payload.to_vec(),
        });
        match &self.query_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn replace_settings_snapshot(&mut self, snapshot: Vec<u8>) -> bool {
        if snapshot == self.snapshot || snapshot.len() > MAX_SETTINGS_SNAPSHOT_BYTES {
            return false;
        }
        self.snapshot = snapshot.clone();
        self.send(ViewerCall::ReplaceSnapshot(snapshot));
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProcessCall {
    Spawn {
        template: String,
        size: Size,
    },
    Write {
        proc: ProcRef,
        bytes: Vec<u8>,
    },
    Resize {
        proc: ProcRef,
        size: Size,
    },
    Signal {
        proc: ProcRef,
        signal: lattice_wasm_runtime::Signal,
    },
    Finish,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProcessHostEvent {
    Begin(ProcessTransactionMode),
    Commit(Vec<ProcessCall>),
    Abort(Vec<ProcessCall>),
}

struct FakeProcessHost {
    tx: SyncSender<ProcessHostEvent>,
    spawn_error: Option<ProcessError>,
    fail_commit_on_spawn: bool,
    pending: Vec<ProcessCall>,
    reserved: Vec<ProcRef>,
    live: Vec<ProcRef>,
}

impl FakeProcessHost {
    fn new() -> (Self, Receiver<ProcessHostEvent>) {
        let (tx, rx) = sync_channel(64);
        (
            Self {
                tx,
                spawn_error: None,
                fail_commit_on_spawn: false,
                pending: Vec::new(),
                reserved: Vec::new(),
                live: Vec::new(),
            },
            rx,
        )
    }

    fn with_spawn_error(error: ProcessError) -> (Self, Receiver<ProcessHostEvent>) {
        let (mut host, rx) = Self::new();
        host.spawn_error = Some(error);
        (host, rx)
    }

    fn send(&self, event: ProcessHostEvent) {
        self.tx.try_send(event).expect("test receiver drains calls");
    }

    fn allocate(&mut self) -> ProcRef {
        let mut candidate = 7_u64;
        while self.reserved.iter().any(|proc| proc.proc() == candidate)
            || self.live.iter().any(|proc| proc.proc() == candidate)
        {
            candidate += 1;
        }
        ProcRef::try_new(candidate, 1).expect("valid fake proc")
    }
}

impl ProcessHost for FakeProcessHost {
    fn begin_transaction(&mut self, mode: ProcessTransactionMode) {
        assert!(self.pending.is_empty() && self.reserved.is_empty());
        self.send(ProcessHostEvent::Begin(mode));
    }

    fn spawn(&mut self, template: &str, size: Size) -> Result<ProcRef, ProcessError> {
        self.pending.push(ProcessCall::Spawn {
            template: template.to_owned(),
            size,
        });
        if let Some(error) = self.spawn_error {
            return Err(error);
        }
        let proc = self.allocate();
        self.reserved.push(proc);
        Ok(proc)
    }

    fn write(&mut self, proc: ProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
        self.pending.push(ProcessCall::Write {
            proc,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    fn resize(&mut self, proc: ProcRef, size: Size) -> Result<(), ProcessError> {
        self.pending.push(ProcessCall::Resize { proc, size });
        Ok(())
    }

    fn signal(
        &mut self,
        proc: ProcRef,
        signal: lattice_wasm_runtime::Signal,
    ) -> Result<(), ProcessError> {
        self.pending.push(ProcessCall::Signal { proc, signal });
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        self.pending.push(ProcessCall::Finish);
        Ok(())
    }

    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        let applied = std::mem::take(&mut self.pending);
        let has_spawn = applied
            .iter()
            .any(|call| matches!(call, ProcessCall::Spawn { .. }));
        if self.fail_commit_on_spawn && has_spawn {
            self.reserved.clear();
            self.send(ProcessHostEvent::Abort(applied));
            return Err(ProcessError::SpawnFailed);
        }
        self.send(ProcessHostEvent::Commit(applied));
        self.live.append(&mut self.reserved);
        Ok(())
    }

    fn abort_transaction(&mut self) {
        let discarded = std::mem::take(&mut self.pending);
        self.reserved.clear();
        self.send(ProcessHostEvent::Abort(discarded));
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

fn viewer(engine: &WasmEngine, grants: ViewerGrants, host: FakeViewerHost) -> ViewerInstanceV1_1 {
    engine
        .compile_viewer_v1_1(ADDITIVE_VIEWER, grants)
        .expect("1.1 viewer fixture compiles")
        .instantiate(host)
        .expect("1.1 viewer instantiates")
}

fn new_viewer(engine: &WasmEngine) -> (ViewerInstanceV1_1, Receiver<ViewerCall>) {
    let (host, rx) = FakeViewerHost::new();
    let mut instance = viewer(engine, ViewerGrants::all(), host);
    instance.load(b"state").expect("load succeeds");
    (instance, rx)
}

fn new_runner(engine: &WasmEngine) -> (RunnerInstanceV1_1, Receiver<ProcessHostEvent>) {
    let (host, rx) = FakeProcessHost::new();
    let mut instance = engine
        .compile_runner_v1_1(CAPABILITY_RUNNER, RunnerGrants::process())
        .expect("1.1 runner fixture compiles")
        .instantiate(host)
        .expect("1.1 runner instantiates");
    instance.init(b"").expect("init succeeds");
    assert_eq!(instance.state().expect("state succeeds"), vec![0]);
    instance
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    while rx.try_recv().is_ok() {}
    (instance, rx)
}

fn drain(rx: &Receiver<ProcessHostEvent>) -> Vec<ProcessHostEvent> {
    rx.try_iter().collect()
}

fn begin_live() -> ProcessHostEvent {
    ProcessHostEvent::Begin(ProcessTransactionMode::Live)
}

fn commit(calls: Vec<ProcessCall>) -> ProcessHostEvent {
    ProcessHostEvent::Commit(calls)
}

fn close_intent(instance: &mut RunnerInstanceV1_1) -> Vec<u8> {
    let state = instance.state().expect("post-intent state succeeds");
    instance
        .finish_intent_transaction()
        .expect("intent boundary closes");
    state
}

fn close_process_event(instance: &mut RunnerInstanceV1_1) {
    instance.state().expect("post-event state succeeds");
    instance
        .finish_process_event_transaction()
        .expect("process-event boundary closes");
}

fn close_query(instance: &mut RunnerInstanceV1_1) {
    instance.state().expect("post-query state succeeds");
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
}

#[expect(
    clippy::too_many_lines,
    reason = "one scripted viewer walk covers host calls, pending query, and result delivery"
)]
#[test]
fn viewer_v1_1_happy_path_routes_host_calls_and_ignores_extra_export() {
    let engine = engine();
    let (mut instance, rx) = new_viewer(&engine);
    instance
        .settings_changed()
        .expect("settings-changed succeeds");
    assert_eq!(
        rx.try_recv().expect("snapshot call"),
        ViewerCall::SettingsSnapshot
    );
    assert_eq!(
        instance.render(&env()).expect("render succeeds"),
        b"tree:0123456789abcdef0123456789abcdef"
    );
    assert!(rx.try_recv().is_err(), "render invokes no host call");
    let actions = instance.handle(b"event").expect("handle succeeds");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method, "echo");
    instance.handle(b"effect").expect("effect call succeeds");
    let call = rx.try_recv().expect("effect call");
    let ViewerCall::Effect { method, payload } = call else {
        panic!("expected effect call, got {call:?}");
    };
    assert_eq!(method, "notify");
    assert_eq!(
        payload,
        [5, b't', b'i', b't', b'l', b'e', 4, b'b', b'o', b'd', b'y']
    );
    instance.handle(b"query").expect("query call succeeds");
    assert_eq!(
        rx.try_recv().expect("query call"),
        ViewerCall::Query {
            method: "search".to_owned(),
            payload: b"payload".to_vec(),
        }
    );
    assert!(instance.query_pending());
    assert_eq!(instance.pending_query_method(), Some("search"));
    assert_eq!(
        instance.pending_query(),
        Some(("search", b"payload".as_slice()))
    );
    let error = instance
        .handle(b"query-twice")
        .expect_err("second query must fail while pending");
    assert_eq!(
        error,
        WasmEngineError::AppError("query already pending".to_owned())
    );
    assert!(rx.try_recv().is_err(), "rejected query calls no host");
    assert_eq!(
        instance.query_result("other", Some(b"response")),
        Err(WasmEngineError::Contract(
            WasmRuntimeError::QueryResultMismatch
        ))
    );
    assert!(!instance.query_pending(), "case=mismatch-clears-pending");
    instance.handle(b"query").expect("query queues");
    assert!(instance.query_pending());
    instance
        .query_result("search", Some(b"response"))
        .expect("query-result succeeds");
    assert!(!instance.query_pending());
    assert_eq!(instance.pending_query_method(), None);
    assert_eq!(instance.pending_query(), None);
    instance
        .handle(b"query")
        .expect("query allowed after result delivery");
    assert!(rx.try_recv().is_ok());
}

#[test]
fn viewer_v1_1_render_and_handle_host_policy_is_enforced() {
    let engine = engine();
    let (mut instance, rx) = new_viewer(&engine);
    assert_eq!(
        instance.handle(b"settings-snapshot-in-handle"),
        Err(WasmEngineError::InvalidEncoding),
        "snapshot outside settings-changed fails per ST-40/WR-62"
    );
    assert!(
        rx.try_recv().is_err(),
        "wrong-context snapshot never calls host"
    );
    assert!(instance.is_dead());
    let (mut instance, _rx) = new_viewer(&engine);
    instance.load(b"settings-trap").expect("mode load succeeds");
    let error = instance
        .settings_changed()
        .expect_err("settings trap must propagate");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(instance.is_dead());
}

#[test]
fn viewer_v1_1_exports_map_app_errors_and_invalid_encoding() {
    let engine = engine();
    let (mut instance, _rx) = new_viewer(&engine);
    instance
        .load(b"settings-error")
        .expect("mode load succeeds");
    assert_eq!(
        instance.settings_changed(),
        Err(WasmEngineError::AppError("settings failed".to_owned()))
    );
    assert!(!instance.is_dead());
    instance.handle(b"query").expect("query queues pending");
    instance
        .query_result("search", None)
        .expect("stock query result ok");
    assert!(instance.load(b"query-result-error").is_ok());
    instance.handle(b"query").expect("query queues pending");
    assert_eq!(
        instance.query_result("search", None),
        Err(WasmEngineError::AppError("query result failed".to_owned()))
    );
    instance.load(b"state").expect("reset mode");
    instance.handle(b"query").expect("query queues pending");
    assert_eq!(
        instance.query_result("search", Some(b"fail")),
        Err(WasmEngineError::AppError("bad response".to_owned()))
    );
    assert_eq!(
        instance.handle(b"bad-effect"),
        Err(WasmEngineError::AppError("unknown-effect".to_owned()))
    );
    instance.handle(b"query").expect("query queues pending");
    let oversized = vec![0u8; 1_048_449];
    assert!(matches!(
        instance.query_result("search", Some(&oversized)),
        Err(WasmEngineError::Contract(_))
    ));
    assert!(!instance.query_pending(), "case=over-bound-clears-pending");
    instance.handle(b"query").expect("query queues pending");
    assert!(matches!(
        instance.query_result("bad.method", None),
        Err(WasmEngineError::Contract(_))
    ));
    assert!(
        !instance.query_pending(),
        "case=invalid-method-clears-pending"
    );
    assert_eq!(
        instance.handle(b"fail-big"),
        Err(WasmEngineError::InvalidEncoding)
    );
    assert!(instance.is_dead());
}

#[test]
fn viewer_v1_1_effect_host_error_roundtrips_as_guest_error() {
    let engine = engine();
    let (mut host, rx) = FakeViewerHost::new();
    host.effect_error = Some("denied".to_owned());
    let mut instance = viewer(&engine, ViewerGrants::all(), host);
    instance.load(b"state").expect("load succeeds");
    let error = instance
        .handle(b"effect")
        .expect_err("host rejection surfaces as guest error");
    assert_eq!(error, WasmEngineError::AppError("denied".to_owned()));
    assert!(matches!(rx.try_recv(), Ok(ViewerCall::Effect { .. })));
    assert!(!instance.is_dead());
    instance.handle(b"query").expect("query queues pending");
    assert_eq!(
        instance.query_result("search", Some(b"fail")),
        Err(WasmEngineError::AppError("bad response".to_owned()))
    );
}

#[test]
fn viewer_v1_1_oversized_snapshot_is_not_delivered() {
    let engine = engine();
    let (mut host, rx) = FakeViewerHost::new();
    host.snapshot_oversize = true;
    let mut instance = viewer(&engine, ViewerGrants::all(), host);
    instance.load(b"state").expect("load succeeds");
    assert_eq!(
        instance.settings_changed(),
        Err(WasmEngineError::InvalidEncoding)
    );
    assert!(instance.is_dead());
    assert_eq!(
        rx.try_recv().expect("snapshot callback called"),
        ViewerCall::SettingsSnapshot
    );
}

#[test]
fn viewer_v1_1_ungranted_or_wrong_world_imports_reject_fail_closed() {
    let engine = engine();
    for grants in [
        ViewerGrants::none(),
        ViewerGrants::none().settings(),
        ViewerGrants::none().effects(),
        ViewerGrants::none().query(),
        ViewerGrants::none().settings().effects(),
        ViewerGrants::none().settings().query(),
        ViewerGrants::none().effects().query(),
    ] {
        let error = engine
            .compile_viewer_v1_1(ADDITIVE_VIEWER, grants)
            .expect_err("missing viewer grants must reject");
        assert_eq!(
            error.code(),
            "wasm_engine.forbidden_import",
            "grants={grants:?}"
        );
    }
    let error = engine
        .compile_viewer_v1_1(CAPABILITY_RUNNER, ViewerGrants::all())
        .expect_err("runner capability import in viewer must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner_v1_1(CAPABILITY_RUNNER, RunnerGrants::none())
        .expect_err("ungranted process interface must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner_v1_1(ADDITIVE_VIEWER, RunnerGrants::process())
        .expect_err("viewer capability imports in runner must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_viewer_v1_1(IMPORTED_1_0, ViewerGrants::all())
        .expect_err("runtime function import must reject");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
}

#[test]
fn v1_1_compile_requires_the_new_exports_and_keeps_1_0_paths() {
    let engine = engine();
    let error = engine
        .compile_viewer_v1_1(VIEWER_1_0, ViewerGrants::all())
        .expect_err("1.0 viewer lacks 1.1 exports");
    assert_eq!(error.code(), "wasm_engine.wrong_world");
    let error = engine
        .compile_runner_v1_1(RUNNER_1_0, RunnerGrants::process())
        .expect_err("1.0 runner lacks 1.1 exports");
    assert_eq!(error.code(), "wasm_engine.wrong_world");
    let error = engine
        .compile_viewer(ADDITIVE_VIEWER)
        .expect_err("1.0 compile path rejects 1.1 capability imports");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
    let error = engine
        .compile_runner(CAPABILITY_RUNNER)
        .expect_err("1.0 compile path rejects 1.1 capability imports");
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
}

#[test]
fn viewer_v1_1_settings_changed_requires_load_and_query_pending_resets() {
    let engine = engine();
    let (host, _rx) = FakeViewerHost::new();
    let mut instance = viewer(&engine, ViewerGrants::all(), host);
    assert_eq!(
        instance.settings_changed().expect_err("load required"),
        WasmEngineError::Contract(lattice_wasm_runtime::WasmRuntimeError::ViewerLoadRequired)
    );
    instance.load(b"state").expect("load succeeds");
    instance
        .settings_changed()
        .expect("settings-changed succeeds");
}

fn proc(proc: u64, epoch: u64) -> ProcRef {
    ProcRef::try_new(proc, epoch).expect("valid proc ref")
}

fn size(cols: u16, rows: u16) -> Size {
    Size::try_new(cols, rows).expect("valid size")
}

fn output_event(proc: ProcRef, bytes: Vec<u8>) -> ProcessEvent {
    ProcessEvent::Output(ProcOutput::try_new(proc, bytes).expect("valid output event"))
}

fn fresh_runner(
    engine: &WasmEngine,
    host: FakeProcessHost,
) -> (RunnerInstanceV1_1, Receiver<ProcessHostEvent>) {
    let compiled = engine
        .compile_runner_v1_1(CAPABILITY_RUNNER, RunnerGrants::process())
        .expect("compiles");
    let (tx, rx) = sync_channel(64);
    let host = FakeProcessHost { tx, ..host };
    let mut instance = compiled.instantiate(host).expect("instantiates");
    instance.init(b"").expect("init succeeds");
    instance.state().expect("state succeeds");
    instance
        .start_transaction_succeeded()
        .expect("start succeeds");
    while rx.try_recv().is_ok() {}
    (instance, rx)
}

#[test]
fn runner_v1_1_process_host_calls_route_in_call_order() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    instance.intent("spawn", b"").expect("spawn succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Spawn {
                template: "shell".to_owned(),
                size: size(80, 24),
            }])
        ]
    );
    instance.intent("write", b"hello").expect("write succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Write {
                proc: proc(7, 1),
                bytes: b"hello".to_vec(),
            }])
        ]
    );
    instance.intent("resize", b"").expect("resize succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Resize {
                proc: proc(7, 1),
                size: size(100, 40),
            }])
        ]
    );
    instance.intent("signal", b"").expect("signal succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Signal {
                proc: proc(7, 1),
                signal: lattice_wasm_runtime::Signal::Term,
            }])
        ]
    );
    instance.intent("finish", b"").expect("finish succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![begin_live(), commit(vec![ProcessCall::Finish])]
    );
}

#[test]
fn runner_v1_1_process_host_validation_and_errors_map_to_process_errors() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    let error = instance
        .intent("spawn_bad_size", b"")
        .expect_err("bad size is refused");
    assert_eq!(
        error,
        WasmEngineError::AppError("size-out-of-range".to_owned())
    );
    assert_eq!(
        drain(&rx),
        vec![begin_live(), ProcessHostEvent::Abort(Vec::new())]
    );
    instance.state().expect("post-error state read");
    instance
        .finish_intent_transaction()
        .expect("failed transaction boundary closes");

    let (host, _old_rx) = FakeProcessHost::with_spawn_error(ProcessError::UnknownTemplate);
    let (mut instance, _rx) = fresh_runner(&engine, host);
    let error = instance.intent("spawn", b"").expect_err("host error maps");
    assert_eq!(
        error,
        WasmEngineError::AppError("unknown-template".to_owned())
    );
    instance.state().expect("state");
    instance
        .finish_intent_transaction()
        .expect("boundary closes");
}

#[test]
fn runner_v1_1_failed_transaction_discards_effects_and_releases_reservations() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    let error = instance
        .intent("spawn_then_fail", b"")
        .expect_err("guest intent error");
    assert_eq!(error, WasmEngineError::AppError("intent failed".to_owned()));
    let events = drain(&rx);
    assert_eq!(
        events,
        vec![
            begin_live(),
            ProcessHostEvent::Abort(vec![ProcessCall::Spawn {
                template: "shell".to_owned(),
                size: size(80, 24),
            }])
        ],
        "failed transaction aborts without commit"
    );
    instance.state().expect("post-error state");
    instance
        .finish_intent_transaction()
        .expect("boundary closes");

    instance.intent("spawn", b"").expect("spawn succeeds");
    close_intent(&mut instance);
    let events = drain(&rx);
    assert_eq!(events[0], begin_live());
    assert_eq!(
        events[1],
        commit(vec![ProcessCall::Spawn {
            template: "shell".to_owned(),
            size: size(80, 24),
        }])
    );
    instance.intent("write", b"hi").expect("write succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Write {
                proc: proc(7, 1),
                bytes: b"hi".to_vec(),
            }])
        ],
        "released reservation is reused"
    );
}

#[test]
fn runner_v1_1_abort_transaction_discards_committed_candidate() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    instance.intent("spawn", b"").expect("spawn succeeds");
    instance.state().expect("state succeeds");
    instance
        .abort_intent_transaction()
        .expect("abort closes boundary");
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            ProcessHostEvent::Abort(vec![ProcessCall::Spawn {
                template: "shell".to_owned(),
                size: size(80, 24),
            }])
        ]
    );
    assert_eq!(instance.stage(), RunnerStage::Ready);
}

#[test]
fn runner_v1_1_process_host_commit_failure_marks_dead() {
    let engine = engine();
    let (mut host, _rx) = FakeProcessHost::new();
    host.fail_commit_on_spawn = true;
    let (mut instance, _rx) = fresh_runner(&engine, host);
    instance
        .intent("spawn", b"")
        .expect("guest export succeeds");
    instance.state().expect("state validates");
    let error = instance
        .finish_intent_transaction()
        .expect_err("process commit failure");
    assert_eq!(error.code(), "wasm_engine.process_host");
    assert!(instance.is_dead());
}

#[test]
fn runner_v1_1_process_events_and_transactions_follow_lifecycle() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    instance
        .process_event(&output_event(proc(7, 1), b"spawn".to_vec()))
        .expect("process event succeeds");
    assert_eq!(
        drain(&rx),
        vec![begin_live()],
        "effects wait for transaction commit"
    );
    close_process_event(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![commit(vec![ProcessCall::Spawn {
            template: "shell".to_owned(),
            size: size(80, 24),
        }])]
    );
    let event =
        ProcessEvent::Exit(ProcExit::try_new(proc(7, 1), ExitStatus::Code(0)).expect("exit"));
    instance.process_event(&event).expect("exit event succeeds");
    close_process_event(&mut instance);
    assert_eq!(drain(&rx), vec![begin_live(), commit(Vec::new())]);
    assert_eq!(
        instance.process_event(&output_event(proc(7, 1), b"fail".to_vec())),
        Err(WasmEngineError::AppError("process event failed".to_owned()))
    );
    assert_eq!(
        drain(&rx),
        vec![begin_live(), ProcessHostEvent::Abort(Vec::new())]
    );
    close_process_event(&mut instance);
    assert_eq!(instance.stage(), RunnerStage::Ready);
}

#[test]
fn runner_v1_1_state_delta_requires_post_state_stage_and_bounds() {
    let engine = engine();
    let (mut instance, _rx) = new_runner(&engine);
    instance.intent("delta", b"").expect("intent succeeds");
    assert!(matches!(
        instance.state_delta(),
        Err(WasmEngineError::Contract(_))
    ));
    instance.state().expect("post-intent state succeeds");
    assert_eq!(instance.state_delta().expect("delta succeeds"), b"delta");
    assert_eq!(
        instance.state_delta(),
        Err(WasmEngineError::Contract(
            WasmRuntimeError::RunnerIntentTransactionIncomplete
        ))
    );
    instance
        .finish_intent_transaction()
        .expect("boundary closes");
    instance
        .intent("delta_empty", b"")
        .expect("intent succeeds");
    assert!(instance.state().is_ok());
    assert_eq!(instance.state_delta().expect("empty delta succeeds"), b"");
    instance
        .finish_intent_transaction()
        .expect("boundary closes");
    instance.intent("delta_big", b"").expect("intent succeeds");
    assert!(instance.state().is_ok());
    assert_eq!(
        instance.state_delta(),
        Err(WasmEngineError::InvalidEncoding)
    );
    assert!(instance.is_dead());
}

#[expect(
    clippy::too_many_lines,
    reason = "one scripted query walk covers discard effects, state-delta rejection, and bounds"
)]
#[test]
fn runner_v1_1_query_is_read_only_and_discards_process_effects() {
    let engine = engine();
    let (mut instance, rx) = new_runner(&engine);
    assert_eq!(
        instance.query("echo", b"payload").expect("query succeeds"),
        b"payload".to_vec()
    );
    assert_eq!(
        drain(&rx),
        vec![
            ProcessHostEvent::Begin(ProcessTransactionMode::Discard),
            ProcessHostEvent::Abort(Vec::new())
        ],
        "discard transaction aborts without commit"
    );
    close_query(&mut instance);
    assert!(drain(&rx).is_empty());
    assert_eq!(
        instance.query("fail", b""),
        Err(WasmEngineError::AppError("query failed".to_owned()))
    );
    close_query(&mut instance);
    let _ = drain(&rx);
    assert_eq!(
        instance
            .query("call_process", b"")
            .expect("discard mode succeeds"),
        b"discarded".to_vec()
    );
    let events = drain(&rx);
    assert_eq!(
        events[0],
        ProcessHostEvent::Begin(ProcessTransactionMode::Discard)
    );
    assert_eq!(
        events[1],
        ProcessHostEvent::Abort(vec![ProcessCall::Spawn {
            template: "shell".to_owned(),
            size: size(80, 24),
        }])
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, ProcessHostEvent::Commit(_))),
        "query never commits process effects"
    );
    instance.state().expect("post-query state succeeds");
    assert_eq!(
        instance.state_delta(),
        Err(WasmEngineError::Contract(
            WasmRuntimeError::RunnerIntentTransactionIncomplete
        ))
    );
    assert_eq!(
        instance.finish_intent_transaction(),
        Err(WasmEngineError::Contract(
            WasmRuntimeError::RunnerIntentTransactionIncomplete
        ))
    );
    instance
        .finish_query_transaction()
        .expect("query boundary closes");
    assert!(matches!(
        instance.query("bad.method", b""),
        Err(WasmEngineError::Contract(_))
    ));
    assert!(!instance.is_dead());
    let error = instance
        .query("echo", &vec![0; MAX_INTENT_BYTES + 1])
        .expect_err("over-bound query payload rejects");
    assert!(matches!(error, WasmEngineError::Contract(_)));
    assert_eq!(
        instance.query("big", b""),
        Err(WasmEngineError::InvalidEncoding)
    );
    assert!(instance.is_dead());
}

#[test]
fn runner_v1_1_query_fuel_limit_traps_and_marks_dead() {
    let limits = EngineLimits {
        call_fuel: 100_000,
        ..EngineLimits::default()
    };
    let engine = WasmEngine::new(limits).expect("engine with small fuel");
    let (mut instance, rx) = new_runner(&engine);
    let error = instance
        .query("loop", b"loop")
        .expect_err("infinite loop in query must exhaust fuel");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(instance.is_dead());
    assert_eq!(
        drain(&rx),
        vec![
            ProcessHostEvent::Begin(ProcessTransactionMode::Discard),
            ProcessHostEvent::Abort(Vec::new())
        ]
    );
}

#[test]
fn runner_v1_1_query_response_bound_matches_contract_constant() {
    assert!(validate_query_response(&vec![0; 1_048_448]).is_ok());
    assert!(validate_query_response(&vec![0; 1_048_449]).is_err());
}

#[test]
fn runner_v1_1_replay_defers_finish_until_commit() {
    let engine = engine();
    let (host, rx) = FakeProcessHost::new();
    let mut instance = engine
        .compile_runner_v1_1(CAPABILITY_RUNNER, RunnerGrants::process())
        .expect("compiles")
        .instantiate(host)
        .expect("instantiates");
    instance.init_replay(b"").expect("replay init succeeds");
    instance
        .process_event(&output_event(proc(7, 1), b"finish".to_vec()))
        .expect("replayed event succeeds");
    assert_eq!(
        drain(&rx),
        vec![ProcessHostEvent::Begin(ProcessTransactionMode::Replay)],
        "replayed finish is deferred until recovery commit"
    );
    assert_eq!(instance.state().expect("state succeeds"), vec![0]);
    instance
        .start_transaction_succeeded()
        .expect("recovery transaction succeeds");
    assert_eq!(
        drain(&rx),
        vec![commit(vec![ProcessCall::Finish])],
        "finish applies only after recovered state commits"
    );
    instance.intent("spawn", b"").expect("live intent succeeds");
    close_intent(&mut instance);
    assert_eq!(
        drain(&rx),
        vec![
            begin_live(),
            commit(vec![ProcessCall::Spawn {
                template: "shell".to_owned(),
                size: size(80, 24),
            }])
        ]
    );
}

#[test]
fn v1_1_grant_and_instance_surfaces_are_usable() {
    let engine = engine();
    let runner_grants = RunnerGrants::none().with_process();
    assert!(runner_grants.allows_process());
    assert!(!RunnerGrants::none().allows_process());
    let viewer_grants = ViewerGrants::none().settings().effects().query();
    assert!(viewer_grants.allows_settings());
    assert!(viewer_grants.allows_effects());
    assert!(viewer_grants.allows_query());
    assert_eq!(ViewerGrants::trusted(), ViewerGrants::all());
    assert!(ViewerGrants::all().allows_query());
    let runner_compiled = engine
        .compile_runner_v1_1(CAPABILITY_RUNNER, runner_grants)
        .expect("runner compiles");
    assert_eq!(runner_compiled.grants(), runner_grants);
    let viewer_compiled = engine
        .compile_viewer_v1_1(ADDITIVE_VIEWER, viewer_grants)
        .expect("viewer compiles");
    assert_eq!(viewer_compiled.grants(), viewer_grants);
    let (host, _rx) = FakeProcessHost::new();
    let mut runner = runner_compiled.instantiate(host).expect("instantiates");
    runner.load(b"state").expect("load succeeds without init");
    runner.state().expect("state succeeds");
    runner
        .start_transaction_failed()
        .expect("start failure hook closes");
    assert_eq!(runner.stage(), RunnerStage::Closed);
    let (host, _rx) = FakeViewerHost::new();
    let mut viewer = viewer_compiled.instantiate(host).expect("instantiates");
    assert!(!viewer.initial_load_completed());
    viewer.load(b"state").expect("load succeeds");
    assert!(viewer.initial_load_completed());
}

#[test]
fn wr_68_manifest_derived_grants_enforce_trust_api_and_spawn_rules() {
    assert!(!RunnerGrants::from_manifest(1, 0, 1, true).allows_process());
    assert!(!RunnerGrants::from_manifest(1, 1, 0, true).allows_process());
    assert!(!RunnerGrants::from_manifest(1, 1, 1, false).allows_process());
    assert!(!RunnerGrants::from_manifest(2, 0, 1, true).allows_process());
    assert!(RunnerGrants::from_manifest(1, 1, 1, true).allows_process());
    assert!(RunnerGrants::from_manifest(1, 5, 2, true).allows_process());
    assert!(!RunnerGrants::from_version(PackageVersion::new(1, 0, 0), 1, true).allows_process());
    assert!(RunnerGrants::from_version(PackageVersion::new(1, 1, 0), 1, true).allows_process());
    assert_eq!(
        ViewerGrants::from_manifest(1, 0, 1, 1, true),
        ViewerGrants::none()
    );
    assert_eq!(
        ViewerGrants::from_manifest(1, 1, 1, 1, false),
        ViewerGrants::none()
    );
    assert_eq!(
        ViewerGrants::from_manifest(2, 0, 1, 1, true),
        ViewerGrants::none()
    );
    assert_eq!(
        ViewerGrants::from_manifest(1, 1, 0, 0, true),
        ViewerGrants::none().effects()
    );
    assert_eq!(
        ViewerGrants::from_manifest(1, 1, 1, 0, true),
        ViewerGrants::none().settings().effects()
    );
    assert_eq!(
        ViewerGrants::from_manifest(1, 1, 0, 1, true),
        ViewerGrants::none().effects().query()
    );
    assert_eq!(
        ViewerGrants::from_manifest(1, 1, 1, 1, true),
        ViewerGrants::all()
    );
    assert_eq!(
        ViewerGrants::from_version(PackageVersion::new(1, 2, 0), 1, 1, true),
        ViewerGrants::all()
    );
    assert_eq!(
        ViewerGrants::from_version(PackageVersion::new(1, 2, 0), 1, 0, true),
        ViewerGrants::none().settings().effects()
    );
    assert_eq!(
        ViewerGrants::from_version(PackageVersion::new(1, 4, 0), 1, 1, true),
        ViewerGrants::none().settings().query()
    );
}

#[test]
fn v1_1_negative_fixtures_reject_wasi_unknown_and_mistyped_exports() {
    let engine = engine();
    let wasi = engine
        .compile_viewer_v1_1(WASI_VIEWER_1_1, ViewerGrants::all())
        .expect_err("WASI import must reject");
    assert_eq!(wasi.code(), "wasm_engine.forbidden_import");
    assert!(
        matches!(&wasi, WasmEngineError::ForbiddenImport { name } if name.contains("wasi")),
        "case=wasi error={wasi:?}"
    );
    let unknown = engine
        .compile_viewer_v1_1(UNKNOWN_VIEWER_1_1, ViewerGrants::all())
        .expect_err("unknown runtime import must reject");
    assert_eq!(unknown.code(), "wasm_engine.forbidden_import");
    assert!(
        matches!(&unknown, WasmEngineError::ForbiddenImport { name } if name.contains("evil")),
        "case=unknown error={unknown:?}"
    );
    let mistyped = engine
        .compile_viewer_v1_1(MISTYPED_VIEWER_1_1, ViewerGrants::all())
        .expect_err("mistyped required export must reject");
    assert_eq!(mistyped.code(), "wasm_engine.wrong_world");
    assert!(
        matches!(
            &mistyped,
            WasmEngineError::WrongWorld { detail, .. } if detail.contains("settings-changed")
        ),
        "case=mistyped error={mistyped:?}"
    );
}

#[test]
fn viewer_v1_1_replaces_cached_settings_snapshot() {
    let engine = engine();
    let (host, rx) = FakeViewerHost::new();
    let mut instance = viewer(&engine, ViewerGrants::all(), host);
    instance.load(b"state").expect("load succeeds");
    let next_snapshot = vec![1, 1, b'a', 5];
    assert!(instance.replace_settings_snapshot(next_snapshot.clone()));
    assert_eq!(
        rx.try_recv().expect("replace reaches host"),
        ViewerCall::ReplaceSnapshot(next_snapshot.clone())
    );
    assert!(!instance.replace_settings_snapshot(next_snapshot));
    assert!(rx.try_recv().is_err(), "unchanged snapshot is not applied");
    instance
        .settings_changed()
        .expect("settings-changed succeeds after replacement");
    assert_eq!(
        rx.try_recv().expect("snapshot fetched"),
        ViewerCall::SettingsSnapshot
    );
}

/// WR-62: `load` may queue a query, and `query-result` may invoke effects and
/// queue the next query.
#[test]
fn viewer_v1_1_load_and_query_result_may_call_their_allowed_hosts() {
    let engine = engine();
    let (mut instance, rx) = new_viewer(&engine);
    instance.load(b"load-query").expect("load queues a query");
    assert_eq!(
        instance.pending_query(),
        Some(("search", b"from-load".as_slice()))
    );
    assert!(matches!(rx.try_recv(), Ok(ViewerCall::Query { .. })));
    instance
        .query_result("search", Some(b"chain"))
        .expect("query-result calls effect and query");
    assert!(matches!(rx.try_recv(), Ok(ViewerCall::Effect { .. })));
    assert!(matches!(rx.try_recv(), Ok(ViewerCall::Query { .. })));
    assert_eq!(
        instance.pending_query(),
        Some(("search", b"next".as_slice())),
        "case=chained-query-stays-pending"
    );
}
