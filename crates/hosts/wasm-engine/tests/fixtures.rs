//! Integration tests over the checked-in fixture components of
//! `fixtures/bin/`. Test names follow the behavior they prove.

#![expect(
    clippy::expect_used,
    reason = "integration tests use expect for fixed valid fixtures"
)]

use lattice_wasm_engine::{
    EngineLimits, RunnerInstance, ViewerInstance, WasmEngine, WasmEngineError,
};
use lattice_wasm_runtime::{Action, MAX_ERROR_BYTES, MAX_INTENT_BYTES, RenderEnv};

const RUNNER: &[u8] = include_bytes!("../fixtures/bin/runner.component.wasm");
const VIEWER: &[u8] = include_bytes!("../fixtures/bin/viewer.component.wasm");
const IMPORTED: &[u8] = include_bytes!("../fixtures/bin/imported.component.wasm");
const MISSING_STATE: &[u8] = include_bytes!("../fixtures/bin/missing-state.component.wasm");
const MISTYPED_STATE: &[u8] = include_bytes!("../fixtures/bin/mistyped-state.component.wasm");
const MISTYPED_VIEWER: &[u8] = include_bytes!("../fixtures/bin/mistyped-viewer.component.wasm");
const MISTYPED_ACTION: &[u8] = include_bytes!("../fixtures/bin/mistyped-action.component.wasm");
const MISTYPED_INTENT: &[u8] = include_bytes!("../fixtures/bin/mistyped-intent.component.wasm");
const ADDITIVE_VIEWER: &[u8] = include_bytes!("../fixtures/bin/additive-viewer.component.wasm");

fn engine() -> WasmEngine {
    WasmEngine::new(EngineLimits::default()).expect("engine with default limits")
}

fn runner(engine: &WasmEngine, bytes: &[u8]) -> RunnerInstance {
    engine
        .compile_runner(bytes)
        .expect("runner fixture compiles")
        .instantiate()
        .expect("runner fixture instantiates")
}

fn viewer(engine: &WasmEngine, bytes: &[u8]) -> ViewerInstance {
    engine
        .compile_viewer(bytes)
        .expect("viewer fixture compiles")
        .instantiate()
        .expect("viewer fixture instantiates")
}

fn ready_runner(engine: &WasmEngine) -> RunnerInstance {
    let mut instance = runner(engine, RUNNER);
    instance.init(b"").expect("init succeeds");
    let state = instance.state().expect("state succeeds");
    assert_eq!(state, b"runner-state");
    instance
        .start_transaction_succeeded()
        .expect("start transaction hook succeeds");
    instance
}

fn loaded_viewer(engine: &WasmEngine, bytes: &[u8]) -> ViewerInstance {
    let mut instance = viewer(engine, bytes);
    instance.load(b"state").expect("viewer load succeeds");
    instance
}

fn render_env() -> RenderEnv {
    // ID-25 encodings: 32 lowercase hexadecimal characters.
    RenderEnv {
        instance: "0123456789abcdef0123456789abcdef".to_owned(),
        project: Some("fedcba9876543210fedcba9876543210".to_owned()),
        focused_instance: None,
        focused_project: None,
    }
}

#[test]
fn runner_happy_path_exact_exports() {
    let engine = engine();
    let mut instance = ready_runner(&engine);
    instance
        .intent("increment", b"payload")
        .expect("intent succeeds");
    let state = instance.state().expect("post-intent state succeeds");
    assert_eq!(state, b"runner-state");
    instance
        .finish_intent_transaction()
        .expect("intent transaction boundary closes");
    assert!(!instance.is_dead());
}

#[test]
fn viewer_happy_path_exact_exports() {
    let engine = engine();
    let mut instance = loaded_viewer(&engine, VIEWER);
    let tree = instance.render(&render_env()).expect("render succeeds");
    assert_eq!(tree, b"tree:0123456789abcdef0123456789abcdef");
    let actions = instance.handle(b"event").expect("handle succeeds");
    assert_eq!(
        actions,
        vec![Action {
            method: "echo".to_owned(),
            payload: b"event".to_vec(),
        }]
    );
}

#[test]
fn viewer_type_only_use_import_is_accepted() {
    // The exact viewer WIT lowers `use types` to a type-only instance
    // import; compilation succeeding at all proves acceptance (WA-2).
    let engine = engine();
    assert!(engine.compile_viewer(VIEWER).is_ok());
}

#[test]
fn runtime_function_import_is_rejected_fail_closed() {
    let engine = engine();
    let error = engine
        .compile_viewer(IMPORTED)
        .expect_err("importing component must reject");
    assert!(
        matches!(error, WasmEngineError::ForbiddenImport { ref name } if name == "evil"),
        "case=forbidden-import error={error:?}"
    );
    assert_eq!(error.code(), "wasm_engine.forbidden_import");
}

#[test]
fn missing_required_export_is_rejected() {
    let engine = engine();
    let error = engine
        .compile_runner(MISSING_STATE)
        .expect_err("component missing state must reject");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "runner",
                ..
            }
        ),
        "case=missing-export error={error:?}"
    );
    assert_eq!(error.code(), "wasm_engine.wrong_world");
}

#[test]
fn mistyped_required_export_is_rejected_before_instantiation() {
    let engine = engine();
    let error = engine
        .compile_runner(MISTYPED_STATE)
        .expect_err("mistyped state export must reject during compilation inspection");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "runner",
                ..
            }
        ),
        "case=mistyped-export error={error:?}"
    );
    assert_eq!(error.code(), "wasm_engine.wrong_world");
}

#[test]
fn mistyped_render_env_record_is_rejected_before_instantiation() {
    let engine = engine();
    let error = engine
        .compile_viewer(MISTYPED_VIEWER)
        .expect_err("mistyped render-env record must reject during inspection");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "viewer",
                ..
            }
        ),
        "case=mistyped-render-env error={error:?}"
    );
}

#[test]
fn mistyped_action_record_is_rejected_before_instantiation() {
    let engine = engine();
    let error = engine
        .compile_viewer(MISTYPED_ACTION)
        .expect_err("mistyped action record must reject during inspection");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "viewer",
                ..
            }
        ),
        "case=mistyped-action error={error:?}"
    );
}

#[test]
fn reordered_intent_parameters_are_rejected_before_instantiation() {
    let engine = engine();
    let error = engine
        .compile_runner(MISTYPED_INTENT)
        .expect_err("reordered intent parameters must reject during inspection");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "runner",
                ..
            }
        ),
        "case=reordered-intent-params error={error:?}"
    );
}

#[test]
fn wrong_world_component_is_rejected() {
    let engine = engine();
    let error = engine
        .compile_viewer(RUNNER)
        .expect_err("runner bytes must reject as viewer");
    assert!(
        matches!(
            error,
            WasmEngineError::WrongWorld {
                world: "viewer",
                ..
            }
        ),
        "case=wrong-world error={error:?}"
    );
}

#[test]
fn malformed_bytes_are_rejected() {
    let engine = engine();
    let error = engine
        .compile_runner(b"not a component")
        .expect_err("garbage must reject");
    assert_eq!(error.code(), "wasm_engine.malformed_component");
}

#[test]
fn app_error_string_roundtrips_and_instance_survives() {
    let engine = engine();
    let mut instance = ready_runner(&engine);
    let error = instance
        .intent("fail", b"payload")
        .expect_err("fail method must app-error");
    assert_eq!(error, WasmEngineError::AppError("intent failed".to_owned()));
    assert_eq!(error.code(), "app-error");
    assert!(!instance.is_dead(), "app-error never kills the instance");
    // An intent app-error still requires the post-intent state read (WH-9).
    instance.state().expect("post-error state read succeeds");
    instance
        .finish_intent_transaction()
        .expect("boundary closes after app-error");
    instance
        .intent("increment", b"")
        .expect("instance accepts intents again");
}

#[test]
fn viewer_app_error_roundtrips_and_completes_load() {
    let engine = engine();
    let mut instance = viewer(&engine, VIEWER);
    let error = instance
        .load(b"fail-load")
        .expect_err("fail-load must app-error");
    assert_eq!(error, WasmEngineError::AppError("load failed".to_owned()));
    assert!(!instance.is_dead());
    // Completion with any result satisfies WR-34, so render may run.
    instance
        .render(&render_env())
        .expect("render succeeds after load app-error");
}

#[test]
fn oversized_guest_error_is_invalid_encoding_and_kills() {
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .load(b"fail-big")
        .expect_err("oversized error string must reject");
    assert_eq!(error, WasmEngineError::InvalidEncoding);
    assert_eq!(error.code(), "invalid-encoding");
    assert!(instance.is_dead());
    assert_eq!(
        MAX_ERROR_BYTES, 4096,
        "fixture error strings exceed the contract bound"
    );
}

#[test]
fn oversized_actions_list_is_invalid_encoding_and_kills() {
    let engine = engine();
    let mut instance = loaded_viewer(&engine, VIEWER);
    let error = instance
        .handle(b"bigactions")
        .expect_err("65 actions must reject");
    assert_eq!(error, WasmEngineError::InvalidEncoding);
    assert!(instance.is_dead());
}

#[test]
fn invalid_action_method_is_invalid_encoding_and_kills() {
    let engine = engine();
    let mut instance = loaded_viewer(&engine, VIEWER);
    let error = instance
        .handle(b"badmethod")
        .expect_err("dotted method must reject");
    assert_eq!(error, WasmEngineError::InvalidEncoding);
    assert!(instance.is_dead());
}

#[test]
fn oversized_state_output_is_invalid_encoding_and_kills() {
    let engine = engine();
    let mut instance = ready_runner(&engine);
    instance
        .intent("set", b"bigstate")
        .expect("mode-setting intent succeeds");
    let error = instance
        .state()
        .expect_err("oversized state output must reject");
    assert_eq!(error, WasmEngineError::InvalidEncoding);
    assert!(instance.is_dead());
}

#[test]
fn trap_marks_dead_and_refuses_every_later_call() {
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    let error = instance.load(b"trap").expect_err("panic must trap");
    assert_eq!(error, WasmEngineError::Trap);
    assert_eq!(error.code(), "trap");
    assert!(instance.is_dead());
    let error = instance.state().expect_err("dead instance refuses calls");
    assert_eq!(error, WasmEngineError::Dead);
    assert_eq!(error.code(), "dead");
    let error = instance
        .load(b"state")
        .expect_err("dead instance refuses every export");
    assert_eq!(error, WasmEngineError::Dead);
}

#[test]
fn memory_limit_traps_invocation_not_host() {
    let limits = EngineLimits {
        memory_bytes: 4 * 1024 * 1024,
        ..EngineLimits::default()
    };
    let engine = WasmEngine::new(limits).expect("engine with small memory");
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .load(b"grow")
        .expect_err("growing past the memory limit must trap");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(instance.is_dead());
}

#[test]
fn fuel_limit_traps_invocation_deterministically() {
    let limits = EngineLimits {
        call_fuel: 100_000,
        ..EngineLimits::default()
    };
    let engine = WasmEngine::new(limits).expect("engine with small fuel");
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .load(b"loop")
        .expect_err("an infinite loop must exhaust fuel");
    assert_eq!(error, WasmEngineError::Trap);
}

#[test]
fn epoch_backstop_interrupts_invocation() {
    let limits = EngineLimits {
        call_time_ms: 50,
        ..EngineLimits::default()
    };
    let engine = WasmEngine::new(limits).expect("engine with small time limit");
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .load(b"loop")
        .expect_err("an infinite loop must hit the wall-clock backstop");
    assert_eq!(error, WasmEngineError::Trap);
}

#[test]
fn epoch_backstop_survives_engine_and_compiled_artifact_drop() {
    let limits = EngineLimits {
        call_time_ms: 50,
        ..EngineLimits::default()
    };
    let compiled = {
        let engine = WasmEngine::new(limits).expect("engine with small time limit");
        let compiled = engine.compile_runner(RUNNER).expect("runner compiles");
        drop(engine);
        compiled
    };
    let mut instance = compiled.instantiate().expect("runner instantiates");
    drop(compiled);
    let start = std::time::Instant::now();
    let error = instance
        .load(b"loop")
        .expect_err("an infinite loop must hit the wall-clock backstop");
    assert_eq!(error, WasmEngineError::Trap);
    assert!(
        start.elapsed() < std::time::Duration::from_millis(500),
        "epoch interruption outlived the facade but took too long: {:?}",
        start.elapsed()
    );
}

#[test]
fn initial_memory_over_limit_is_classified_as_resource_trap() {
    let limits = EngineLimits {
        memory_bytes: 64 * 1024,
        ..EngineLimits::default()
    };
    let engine = WasmEngine::new(limits).expect("engine with tiny memory");
    let error = engine
        .compile_runner(RUNNER)
        .expect("runner compiles")
        .instantiate()
        .expect_err("initial memory must exceed the tiny instance limit");
    assert_eq!(error, WasmEngineError::Trap);
}

#[test]
fn oversized_input_is_rejected_before_guest_invocation() {
    // The payload starts with `loop`: if the guest were invoked it would
    // burn its whole fuel budget and trap. A fast contract error proves the
    // invocation never happened (WA-11).
    let engine = engine();
    let mut instance = ready_runner(&engine);
    let mut payload = b"loop".to_vec();
    payload.resize(MAX_INTENT_BYTES + 1, 0);
    let error = instance
        .intent("increment", &payload)
        .expect_err("oversized payload must reject");
    assert!(
        matches!(error, WasmEngineError::Contract(_)),
        "case=input-bound error={error:?}"
    );
    assert_eq!(error.code(), "wasm_runtime.bound");
    assert!(!instance.is_dead());
    instance
        .state()
        .expect("instance is unaffected by the rejected input");
}

#[test]
fn invalid_input_method_is_rejected_before_guest_invocation() {
    let engine = engine();
    let mut instance = ready_runner(&engine);
    let error = instance
        .intent("bad.method", b"")
        .expect_err("dotted method must reject");
    assert!(matches!(error, WasmEngineError::Contract(_)));
    assert!(!instance.is_dead());
}

#[test]
fn nonempty_init_params_are_rejected_in_v1() {
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .init(b"params")
        .expect_err("nonzero v1 params must reject");
    assert_eq!(error.code(), "wasm_runtime.nonempty_init_params");
    assert!(!instance.is_dead());
}

#[test]
fn viewer_ordering_requires_initial_load_first() {
    let engine = engine();
    let mut instance = viewer(&engine, VIEWER);
    let error = instance
        .render(&render_env())
        .expect_err("render before load must reject");
    assert_eq!(error.code(), "wasm_runtime.viewer_load_required");
    let error = instance
        .handle(b"event")
        .expect_err("handle before load must reject");
    assert_eq!(error.code(), "wasm_runtime.viewer_load_required");
    instance.load(b"state").expect("load succeeds");
    instance
        .render(&render_env())
        .expect("render allowed after load");
}

#[test]
fn runner_ordering_requires_exactly_one_start_export() {
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    let error = instance
        .intent("increment", b"")
        .expect_err("intent before init must reject");
    assert_eq!(error.code(), "wasm_runtime.runner_start_required");
    let error = instance.state().expect_err("state before init must reject");
    assert_eq!(error.code(), "wasm_runtime.runner_start_required");
    instance.init(b"").expect("init succeeds");
    let error = instance
        .init(b"")
        .expect_err("a second start export must reject");
    assert_eq!(error.code(), "wasm_runtime.runner_start_already_used");
}

#[test]
fn runner_intent_is_blocked_until_start_transaction_succeeds() {
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    instance.init(b"").expect("init succeeds");
    instance.state().expect("state succeeds");
    let error = instance
        .intent("increment", b"")
        .expect_err("intent before transaction success must reject");
    assert_eq!(
        error.code(),
        "wasm_runtime.runner_start_transaction_incomplete"
    );
    instance
        .start_transaction_succeeded()
        .expect("host hook succeeds");
    instance
        .intent("increment", b"")
        .expect("intent now allowed");
}

#[test]
fn runner_intent_requires_post_intent_state_and_boundary() {
    let engine = engine();
    let mut instance = ready_runner(&engine);
    instance.intent("increment", b"").expect("intent succeeds");
    let error = instance
        .intent("increment", b"")
        .expect_err("nested intent must reject");
    assert_eq!(error.code(), "wasm_runtime.runner_intent_state_required");
    instance.state().expect("post-intent state succeeds");
    let error = instance
        .intent("increment", b"")
        .expect_err("intent before boundary close must reject");
    assert_eq!(
        error.code(),
        "wasm_runtime.runner_intent_transaction_incomplete"
    );
    instance
        .finish_intent_transaction()
        .expect("boundary closes");
    instance
        .intent("increment", b"")
        .expect("intent allowed again");
}

#[test]
fn additive_unknown_minor_export_is_ignored() {
    let engine = engine();
    let mut instance = loaded_viewer(&engine, ADDITIVE_VIEWER);
    let tree = instance.render(&render_env()).expect("render succeeds");
    assert_eq!(tree, b"tree:0123456789abcdef0123456789abcdef");
    let actions = instance.handle(b"event").expect("handle succeeds");
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].method, "echo");
}

#[test]
fn engine_drop_stops_ticker_cleanly() {
    for _ in 0..8 {
        let engine = engine();
        drop(engine);
    }
}

#[test]
fn failure_class_mapping_is_stable() {
    assert_eq!(
        WasmEngineError::Trap.failure_class(),
        Some(lattice_wasm_runtime::FailureClass::Trap)
    );
    assert_eq!(
        WasmEngineError::AppError("x".to_owned()).failure_class(),
        Some(lattice_wasm_runtime::FailureClass::AppError)
    );
    assert_eq!(
        WasmEngineError::InvalidEncoding.failure_class(),
        Some(lattice_wasm_runtime::FailureClass::InvalidEncoding)
    );
    assert_eq!(
        WasmEngineError::Dead.failure_class(),
        Some(lattice_wasm_runtime::FailureClass::Dead)
    );
    assert_eq!(WasmEngineError::Engine.failure_class(), None);
}

#[test]
fn runner_start_transaction_failure_closes_instance() {
    use lattice_wasm_runtime::RunnerStage;
    let engine = engine();
    let mut instance = runner(&engine, RUNNER);
    assert_eq!(instance.stage(), RunnerStage::Created);
    instance.init(b"").expect("init succeeds");
    assert_eq!(instance.stage(), RunnerStage::StartExportSucceeded);
    instance.state().expect("state succeeds");
    assert_eq!(instance.stage(), RunnerStage::StartStateRead);
    instance
        .start_transaction_failed()
        .expect("host hook succeeds");
    assert_eq!(instance.stage(), RunnerStage::Closed);
    let error = instance.state().expect_err("closed instance refuses calls");
    assert_eq!(error.code(), "wasm_runtime.runner_instance_closed");
}

#[test]
fn viewer_exposes_initial_load_completion() {
    let engine = engine();
    let mut instance = viewer(&engine, VIEWER);
    assert!(!instance.initial_load_completed());
    instance.load(b"state").expect("load succeeds");
    assert!(instance.initial_load_completed());
}

#[test]
fn engine_exposes_spec_default_limits() {
    use lattice_wasm_runtime::{MAX_CALL_FUEL, MAX_CALL_TIME_MS, MAX_GUEST_MEMORY_BYTES};
    let engine = engine();
    let limits = engine.limits();
    assert_eq!(limits.memory_bytes, MAX_GUEST_MEMORY_BYTES, "case=memory");
    assert_eq!(limits.call_fuel, MAX_CALL_FUEL, "case=fuel");
    assert_eq!(limits.call_time_ms, MAX_CALL_TIME_MS, "case=time");
}

#[test]
fn engine_limits_are_clamped_to_spec_maxima() {
    use lattice_wasm_runtime::{MAX_CALL_FUEL, MAX_CALL_TIME_MS, MAX_GUEST_MEMORY_BYTES};
    let engine = WasmEngine::new(EngineLimits {
        memory_bytes: usize::MAX,
        call_fuel: u64::MAX,
        call_time_ms: u64::MAX,
    })
    .expect("oversized configured limits clamp instead of weakening sandbox");
    assert_eq!(
        engine.limits(),
        EngineLimits {
            memory_bytes: MAX_GUEST_MEMORY_BYTES,
            call_fuel: MAX_CALL_FUEL,
            call_time_ms: MAX_CALL_TIME_MS,
        }
    );
}

#[test]
fn smaller_engine_limits_remain_exact() {
    let configured = EngineLimits {
        memory_bytes: 4 * 1024 * 1024,
        call_fuel: 1000,
        call_time_ms: 25,
    };
    let engine = WasmEngine::new(configured).expect("small limits are valid");
    assert_eq!(engine.limits(), configured);
}
