use lattice_input_events::IE_MAX_EVENT_BYTES;
use lattice_sync_state::{Node, Registry, SyncStateError, encode_node};

use crate::{
    APP_WIT_V1, Action, ENVELOPE_HEADROOM_BYTES, FIRST_REJECTED_WIT_VERSION, FailureClass,
    IntentResult, MAX_ACTIONS, MAX_CALL_FUEL, MAX_CALL_TIME_MS, MAX_CONSECUTIVE_RUNNER_FAILURES,
    MAX_ERROR_BYTES, MAX_GUEST_MEMORY_BYTES, MAX_INTENT_BYTES, MAX_METHOD_BYTES, MAX_PARAMS_BYTES,
    MAX_STATE_BYTES, MAX_VIEWER_TRAPS, MIN_ACCEPTED_WIT_VERSION, PackageVersion, RenderEnv,
    RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage, ViewerExport,
    ViewerInvocationOrder, WasmRuntimeError, World, decode_intent_result, decode_state_bytes,
    encode_intent_result, validate_action_segment, validate_actions, validate_guest_error,
    validate_handle_event_bytes, validate_init_params_v1, validate_intent, validate_render_env,
    validate_state_bytes,
};
use crate::{AppIntentMethod, is_valid_app_id, parse_app_intent_method};

const ID_A: &str = "00000000000000000000000000000000";
const ID_B: &str = "11111111111111111111111111111111";

fn env() -> RenderEnv {
    RenderEnv {
        instance: ID_A.to_owned(),
        project: Some(ID_B.to_owned()),
        focused_instance: Some(ID_B.to_owned()),
        focused_project: Some(ID_B.to_owned()),
    }
}

fn action(method: &str, payload_len: usize) -> Action {
    Action {
        method: method.to_owned(),
        payload: vec![0; payload_len],
    }
}

fn ready_runner() -> RunnerInvocationOrder {
    let mut order = RunnerInvocationOrder::new();
    order.begin(RunnerExport::Init).expect("begin init");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("finish init");
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("finish state");
    order
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    order
}

#[test]
fn wit_snapshot_is_byte_identical_to_wa1() {
    let spec = include_str!("../../../../docs/specs/app_sdk/15-wasm-runtime-wit.md");
    let start = spec
        .find("```wit\n")
        .map(|index| index + "```wit\n".len())
        .expect("WA-1 wit code block exists");
    let end = spec[start..]
        .find("\n```")
        .map(|index| start + index + 1)
        .expect("WA-1 wit code block ends");
    assert_eq!(APP_WIT_V1, &spec[start..end], "case=wa1-byte-identical");
}

#[test]
fn bound_constants_have_the_chosen_contract_values() {
    let cases = [
        ("state", MAX_STATE_BYTES, 1_048_448),
        ("intent", MAX_INTENT_BYTES, 65_536),
        ("params", MAX_PARAMS_BYTES, 4096),
        ("method", MAX_METHOD_BYTES, 256),
        ("error", MAX_ERROR_BYTES, 4096),
        ("actions", MAX_ACTIONS, 64),
        ("headroom", ENVELOPE_HEADROOM_BYTES, 64),
        ("guest-memory", MAX_GUEST_MEMORY_BYTES, 64 * 1024 * 1024),
    ];
    for (name, got, want) in cases {
        assert_eq!(got, want, "case={name}");
    }
    assert_eq!(MAX_CALL_FUEL, 1_000_000_000, "case=fuel");
    assert_eq!(MAX_CALL_TIME_MS, 1000, "case=time-ms");
    assert_eq!(MAX_CONSECUTIVE_RUNNER_FAILURES, 3, "case=runner-failures");
    assert_eq!(MAX_VIEWER_TRAPS, 3, "case=viewer-traps");
    let capability_bounds = [
        (
            "settings-snapshot",
            crate::MAX_SETTINGS_SNAPSHOT_BYTES,
            65_536,
        ),
        ("effect-payload", crate::MAX_EFFECT_PAYLOAD_BYTES, 65_536),
        ("query-response", crate::MAX_QUERY_RESPONSE_BYTES, 1_048_448),
        ("snapshot", crate::MAX_SNAPSHOT_BYTES, 1_048_512),
        ("process-event", crate::MAX_PROCESS_EVENT_BYTES, 32_768),
        ("manifest-queries", crate::MAX_MANIFEST_QUERIES, 64),
        ("setting-name", crate::MAX_SETTING_NAME_BYTES, 64),
        ("setting-text", crate::MAX_SETTING_TEXT_BYTES, 1024),
        ("setting-values", crate::MAX_SETTING_VALUES, 64),
        ("spawn-templates", crate::MAX_SPAWN_TEMPLATES, 16),
        ("spawn-name", crate::MAX_SPAWN_NAME_BYTES, 64),
        ("spawn-args", crate::MAX_SPAWN_ARGS, 64),
        ("spawn-arg-bytes", crate::MAX_SPAWN_ARG_BYTES, 4096),
        ("spawn-env-vars", crate::MAX_SPAWN_ENV_VARS, 64),
        ("spawn-env-bytes", crate::MAX_SPAWN_ENV_BYTES, 4096),
        ("output-chunk", crate::PROC_OUTPUT_CHUNK_MAX_BYTES, 16_384),
        ("output-tail", crate::PROC_OUTPUT_TAIL_MAX_BYTES, 16_777_216),
        ("input-queue", crate::PROC_INPUT_QUEUE_MAX_BYTES, 65_536),
        ("host-queue", crate::PROC_HOST_QUEUE_LEN, 64),
        ("proc-slots", crate::PROC_SLOTS, 64),
        (
            "capability-target",
            crate::CAPABILITY_TARGET_MAX_BYTES,
            4096,
        ),
        ("net-host", crate::NET_HOST_MAX_BYTES, 253),
        ("capability-resources", crate::MAX_CAPABILITY_RESOURCES, 64),
        ("transfer-chunk", crate::MAX_TRANSFER_CHUNK_BYTES, 65_536),
        ("write-max", crate::WRITE_MAX_BYTES, 1_048_576),
        ("open-handles", crate::MAX_OPEN_HANDLES, 64),
    ];
    for (name, got, want) in capability_bounds {
        assert_eq!(got, want, "case={name}");
    }
    assert_eq!(crate::MAX_PTY_COLS, 512, "case=pty-cols");
    assert_eq!(crate::MAX_PTY_ROWS, 256, "case=pty-rows");
}

#[test]
fn world_names_exports_and_failure_codes_are_exact() {
    assert_eq!(World::Viewer.name(), "viewer", "case=viewer-name");
    assert_eq!(World::Runner.name(), "runner", "case=runner-name");
    assert_eq!(
        World::from_name("viewer"),
        Some(World::Viewer),
        "case=viewer-parse"
    );
    assert_eq!(
        World::from_name("runner"),
        Some(World::Runner),
        "case=runner-parse"
    );
    assert_eq!(World::from_name("Viewer"), None, "case=case-sensitive");
    assert_eq!(
        World::Viewer.required_exports_v1(),
        &["load", "render", "handle"],
        "case=viewer-exports"
    );
    assert_eq!(
        World::Runner.required_exports_v1(),
        &["init", "load", "intent", "state"],
        "case=runner-exports"
    );
    let classes = [
        (FailureClass::Trap, "trap"),
        (FailureClass::Dead, "dead"),
        (FailureClass::InvalidEncoding, "invalid-encoding"),
        (FailureClass::AppError, "app-error"),
    ];
    for (class, want) in classes {
        assert_eq!(class.code(), want, "case={want}");
    }
}

#[test]
fn wr4_version_acceptance_boundaries_are_exact() {
    let cases = [
        ("zero", PackageVersion::new(0, 0, 0), false),
        ("before-one", PackageVersion::new(0, 999, 999), false),
        ("minimum", MIN_ACCEPTED_WIT_VERSION, true),
        ("one-minor", PackageVersion::new(1, 1, 0), true),
        ("one-high", PackageVersion::new(1, 999, 999), true),
        ("first-rejected", FIRST_REJECTED_WIT_VERSION, false),
        ("after-two", PackageVersion::new(2, 0, 1), false),
    ];
    for (name, version, want) in cases {
        assert_eq!(version.accepted_by_v1_host(), want, "case={name}");
    }
    assert_eq!(
        MIN_ACCEPTED_WIT_VERSION.to_string(),
        "1.0.0",
        "case=min-display"
    );
    assert_eq!(
        FIRST_REJECTED_WIT_VERSION.to_string(),
        "2.0.0",
        "case=max-display"
    );
}

#[test]
fn state_bytes_accept_bound_and_reject_one_past_it() {
    let boundary = vec![0; MAX_STATE_BYTES];
    assert_eq!(validate_state_bytes(&boundary), Ok(()), "case=boundary");
    let oversized = vec![0; MAX_STATE_BYTES + 1];
    assert_eq!(
        validate_state_bytes(&oversized),
        Err(WasmRuntimeError::Bound {
            what: "state-bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn state_decode_requires_canonical_valid_root_node() {
    let registry = Registry::new();
    let encoded = encode_node(&Node::Null);
    assert_eq!(encoded, &[0], "case=null-golden");
    assert_eq!(
        decode_state_bytes(&encoded, &registry),
        Ok(Node::Null),
        "case=valid"
    );
    let cases: &[(&str, &[u8])] = &[
        ("empty", &[]),
        ("trailing", &[0, 0]),
        ("unknown-variant", &[8]),
        ("noncanonical-varint", &[0x80, 0x00]),
    ];
    for (name, bytes) in cases {
        assert!(
            matches!(
                decode_state_bytes(bytes, &registry),
                Err(WasmRuntimeError::InvalidState(_))
            ),
            "case={name}"
        );
    }
}

#[test]
fn v1_init_params_must_be_exactly_empty() {
    assert_eq!(validate_init_params_v1(&[]), Ok(()), "case=empty");
    for (name, bytes) in [
        ("one", vec![0]),
        ("boundary", vec![0; MAX_PARAMS_BYTES]),
        ("oversized", vec![0; MAX_PARAMS_BYTES + 1]),
    ] {
        assert_eq!(
            validate_init_params_v1(&bytes),
            Err(WasmRuntimeError::NonEmptyInitParams),
            "case={name}"
        );
    }
}

#[test]
fn action_segment_grammar_is_pm1_final_segment_only() {
    for name in ["a", "0", "abc_def9", &"a".repeat(MAX_METHOD_BYTES)] {
        assert_eq!(validate_action_segment(name), Ok(()), "case=valid:{name}");
    }
    let invalid = [
        "_a",
        "A",
        "a-b",
        "a.b",
        "å",
        "app.echo.instance.action",
        &"a".repeat(MAX_METHOD_BYTES + 1),
    ];
    for name in invalid {
        assert!(
            validate_action_segment(name).is_err(),
            "case=invalid:{name}"
        );
    }
    assert_eq!(
        validate_action_segment(""),
        Err(WasmRuntimeError::EmptyMethod),
        "case=empty"
    );
    assert_eq!(
        validate_action_segment("_a"),
        Err(WasmRuntimeError::InvalidMethodSegment),
        "case=underscore-start"
    );
    assert_eq!(
        validate_action_segment(&"a".repeat(MAX_METHOD_BYTES + 1)),
        Err(WasmRuntimeError::Bound {
            what: "method-bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn intent_payload_accepts_bound_and_rejects_one_past_it() {
    let boundary = vec![0; MAX_INTENT_BYTES];
    assert_eq!(validate_intent("run", &boundary), Ok(()), "case=boundary");
    let oversized = vec![0; MAX_INTENT_BYTES + 1];
    assert_eq!(
        validate_intent("run", &oversized),
        Err(WasmRuntimeError::Bound {
            what: "intent-bytes"
        }),
        "case=oversized"
    );
    assert_eq!(
        validate_intent("bad.method", &boundary),
        Err(WasmRuntimeError::InvalidMethodSegment),
        "case=method-first"
    );
}

#[test]
fn action_list_enforces_count_and_each_action() {
    let boundary = vec![action("run", MAX_INTENT_BYTES); MAX_ACTIONS];
    assert_eq!(validate_actions(&boundary), Ok(()), "case=boundary");
    let too_many = vec![action("run", 0); MAX_ACTIONS + 1];
    assert_eq!(
        validate_actions(&too_many),
        Err(WasmRuntimeError::Bound { what: "actions" }),
        "case=too-many"
    );
    let bad_payload = [action("run", MAX_INTENT_BYTES + 1)];
    assert_eq!(
        validate_actions(&bad_payload),
        Err(WasmRuntimeError::Bound {
            what: "intent-bytes"
        }),
        "case=bad-payload"
    );
    let bad_method = [action("", 0)];
    assert_eq!(
        validate_actions(&bad_method),
        Err(WasmRuntimeError::EmptyMethod),
        "case=bad-method"
    );
}

#[test]
fn handle_event_bytes_use_input_event_bound() {
    let boundary = vec![0; IE_MAX_EVENT_BYTES];
    assert_eq!(
        validate_handle_event_bytes(&boundary),
        Ok(()),
        "case=boundary"
    );
    let oversized = vec![0; IE_MAX_EVENT_BYTES + 1];
    assert_eq!(
        validate_handle_event_bytes(&oversized),
        Err(WasmRuntimeError::Bound {
            what: "event-bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn guest_error_accepts_bound_and_rejects_one_past_it() {
    let boundary = "x".repeat(MAX_ERROR_BYTES);
    assert_eq!(validate_guest_error(&boundary), Ok(()), "case=boundary");
    assert_eq!(validate_guest_error(""), Ok(()), "case=empty-valid");
    let oversized = "x".repeat(MAX_ERROR_BYTES + 1);
    assert_eq!(
        validate_guest_error(&oversized),
        Err(WasmRuntimeError::Bound {
            what: "error-bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn render_env_accepts_valid_id25_and_rejects_each_invalid_field() {
    assert_eq!(validate_render_env(&env()), Ok(()), "case=all-valid");
    let mut absent = env();
    absent.project = None;
    absent.focused_instance = None;
    absent.focused_project = None;
    assert_eq!(validate_render_env(&absent), Ok(()), "case=absent-valid");

    let cases = [
        ("instance", "instance"),
        ("project", "project"),
        ("focused_instance", "focused_instance"),
        ("focused_project", "focused_project"),
    ];
    for (field, want) in cases {
        let mut invalid = env();
        match field {
            "instance" => invalid.instance = "not-an-id".to_owned(),
            "project" => invalid.project = Some("not-an-id".to_owned()),
            "focused_instance" => invalid.focused_instance = Some("not-an-id".to_owned()),
            "focused_project" => invalid.focused_project = Some("not-an-id".to_owned()),
            _ => unreachable!("fixed case table"),
        }
        assert_eq!(
            validate_render_env(&invalid),
            Err(WasmRuntimeError::InvalidIdEncoding { field: want }),
            "case={field}"
        );
    }

    let mut uppercase = env();
    uppercase.instance = ID_A.replace('0', "A");
    assert!(
        matches!(
            validate_render_env(&uppercase),
            Err(WasmRuntimeError::InvalidIdEncoding { field: "instance" })
        ),
        "case=uppercase-instance"
    );
}

#[test]
fn intent_result_golden_bytes_are_exact() {
    let cases: &[(&str, IntentResult, &[u8])] = &[
        ("ok", IntentResult::Ok, &[0]),
        ("empty-error", IntentResult::Error(String::new()), &[1, 0]),
        (
            "one-error",
            IntentResult::Error("a".to_owned()),
            &[1, 1, b'a'],
        ),
        (
            "hello-error",
            IntentResult::Error("hello".to_owned()),
            &[1, 5, b'h', b'e', b'l', b'l', b'o'],
        ),
    ];
    for (name, value, want) in cases {
        assert_eq!(encode_intent_result(value), *want, "case={name}");
        assert_eq!(decode_intent_result(want), Ok(value.clone()), "case={name}");
    }
}

#[test]
fn intent_result_enforces_error_string_bound() {
    let boundary = IntentResult::Error("x".repeat(MAX_ERROR_BYTES));
    let encoded = encode_intent_result(&boundary);
    assert_eq!(
        decode_intent_result(&encoded),
        Ok(boundary),
        "case=boundary"
    );
    let oversized = IntentResult::Error("x".repeat(MAX_ERROR_BYTES + 1));
    let encoded = encode_intent_result(&oversized);
    assert_eq!(
        decode_intent_result(&encoded),
        Err(WasmRuntimeError::Bound {
            what: "error-bytes"
        }),
        "case=oversized"
    );
}

#[test]
fn intent_result_rejects_malformed_trailing_and_noncanonical_bytes() {
    let cases: &[(&str, &[u8])] = &[
        ("empty", &[]),
        ("unknown-variant", &[2]),
        ("trailing-after-ok", &[0, 0]),
        ("truncated-error", &[1]),
        ("missing-error-byte", &[1, 1]),
        ("noncanonical-variant-zero", &[0x80, 0x00]),
        ("noncanonical-empty-string-length", &[1, 0x80, 0x00]),
    ];
    for (name, bytes) in cases {
        assert_eq!(
            decode_intent_result(bytes),
            Err(WasmRuntimeError::Decode),
            "case={name}"
        );
    }
}

#[test]
fn viewer_invocations_serialize_and_require_initial_load_completion() {
    let mut order = ViewerInvocationOrder::new();
    assert_eq!(
        order.begin(ViewerExport::Render),
        Err(WasmRuntimeError::ViewerLoadRequired),
        "case=render-before-load"
    );
    order.begin(ViewerExport::Load).expect("begin load");
    assert_eq!(
        order.begin(ViewerExport::Handle),
        Err(WasmRuntimeError::InvocationBusy),
        "case=nested-handle"
    );
    assert_eq!(
        order.finish_ok(ViewerExport::Render),
        Err(WasmRuntimeError::InvocationMismatch),
        "case=wrong-finish"
    );
    order.finish_ok(ViewerExport::Load).expect("finish load");
    assert!(order.initial_load_completed(), "case=load-completed");
    order.begin(ViewerExport::Render).expect("begin render");
    order
        .finish_err(ViewerExport::Render)
        .expect("finish render");
    order.begin(ViewerExport::Handle).expect("begin handle");
    assert_eq!(order.active(), Some(ViewerExport::Handle), "case=active");
}

#[test]
fn viewer_failed_load_still_counts_as_completion_for_ordering() {
    let mut order = ViewerInvocationOrder::new();
    order.begin(ViewerExport::Load).expect("begin load");
    order.finish_err(ViewerExport::Load).expect("finish load");
    assert!(
        order.initial_load_completed(),
        "case=completion-not-success"
    );
    assert_eq!(
        order.begin(ViewerExport::Render),
        Ok(()),
        "case=render-after-completion"
    );
}

#[test]
fn runner_start_is_exactly_one_init_or_load_and_serializes() {
    let mut order = RunnerInvocationOrder::new();
    assert_eq!(order.stage(), RunnerStage::Created, "case=created");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerStartRequired),
        "case=intent-first"
    );
    assert_eq!(
        order.begin(RunnerExport::State),
        Err(WasmRuntimeError::RunnerStartRequired),
        "case=state-first"
    );
    order.begin(RunnerExport::Init).expect("begin init");
    assert_eq!(order.active(), Some(RunnerExport::Init), "case=active");
    assert_eq!(
        order.begin(RunnerExport::State),
        Err(WasmRuntimeError::InvocationBusy),
        "case=nested-state"
    );
    order
        .finish(RunnerExport::Init, RunnerCompletion::Trap)
        .expect("finish init trap");
    assert_eq!(order.stage(), RunnerStage::Closed, "case=closed");
    assert_eq!(
        order.begin(RunnerExport::Load),
        Err(WasmRuntimeError::RunnerInstanceClosed),
        "case=no-second-start"
    );
}

#[test]
fn runner_intent_waits_for_successful_start_transaction() {
    let mut order = RunnerInvocationOrder::new();
    order
        .begin(RunnerExport::Load)
        .expect("begin recovery load");
    order
        .finish(RunnerExport::Load, RunnerCompletion::Success)
        .expect("finish load");
    assert_eq!(
        order.stage(),
        RunnerStage::StartExportSucceeded,
        "case=start-export"
    );
    assert_eq!(
        order.begin(RunnerExport::Init),
        Err(WasmRuntimeError::RunnerStartAlreadyUsed),
        "case=second-start"
    );
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerStartTransactionIncomplete),
        "case=intent-before-state"
    );
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("finish state");
    order
        .start_transaction_succeeded()
        .expect("start transaction succeeds");
    assert_eq!(order.stage(), RunnerStage::Ready, "case=ready");
    order.begin(RunnerExport::Intent).expect("begin intent");
}

#[test]
fn runner_start_transaction_can_fail_only_after_state_read() {
    let mut order = RunnerInvocationOrder::new();
    assert_eq!(
        order.start_transaction_succeeded(),
        Err(WasmRuntimeError::RunnerStartTransactionIncomplete),
        "case=success-too-early"
    );
    order.begin(RunnerExport::Init).expect("begin init");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("finish init");
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("finish state");
    order
        .start_transaction_failed()
        .expect("host validation may fail transaction");
    assert_eq!(order.stage(), RunnerStage::Closed, "case=closed");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerInstanceClosed),
        "case=no-intent-after-close"
    );
}

#[test]
fn consecutive_intents_without_state_are_rejected() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order
        .finish(RunnerExport::Intent, RunnerCompletion::Success)
        .expect("finish intent");
    assert_eq!(
        order.stage(),
        RunnerStage::IntentCompleted,
        "case=intent-completed"
    );
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerIntentStateRequired),
        "case=second-intent-without-state"
    );
    assert_eq!(
        order.finish_intent_transaction(),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete),
        "case=boundary-before-state"
    );
    assert_eq!(
        order.begin(RunnerExport::State),
        Ok(()),
        "case=exactly-state-next"
    );
}

#[test]
fn second_intent_before_explicit_transaction_boundary_is_rejected() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order
        .finish(RunnerExport::Intent, RunnerCompletion::Success)
        .expect("finish intent");
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("finish state");
    assert_eq!(
        order.stage(),
        RunnerStage::IntentStateRead,
        "case=intent-state-read"
    );
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete),
        "case=boundary-open-intent"
    );
    assert_eq!(
        order.begin(RunnerExport::State),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete),
        "case=boundary-open-second-state"
    );
    order
        .finish_intent_transaction()
        .expect("finish ordering boundary");
    assert_eq!(order.stage(), RunnerStage::Ready, "case=ready");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Ok(()),
        "case=intent-after-boundary"
    );
}

#[test]
fn guest_app_error_in_intent_still_requires_state() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order
        .finish(RunnerExport::Intent, RunnerCompletion::AppError)
        .expect("finish app error");
    assert_eq!(
        order.stage(),
        RunnerStage::IntentCompleted,
        "case=app-error-completes-intent"
    );
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerIntentStateRequired),
        "case=state-still-required"
    );
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("finish state");
    order
        .finish_intent_transaction()
        .expect("finish ordering boundary");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Ok(()),
        "case=intent-after-error-transaction"
    );
}

#[test]
fn trap_in_intent_closes_component_guard() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order
        .finish(RunnerExport::Intent, RunnerCompletion::Trap)
        .expect("finish trap");
    assert_eq!(order.stage(), RunnerStage::Closed, "case=closed");
    assert_eq!(
        order.begin(RunnerExport::State),
        Err(WasmRuntimeError::RunnerInstanceClosed),
        "case=no-state-after-trap"
    );
}

#[test]
fn trap_in_post_intent_state_closes_component_guard() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order
        .finish(RunnerExport::Intent, RunnerCompletion::Success)
        .expect("finish intent");
    order.begin(RunnerExport::State).expect("begin state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Trap)
        .expect("finish state trap");
    assert_eq!(order.stage(), RunnerStage::Closed, "case=closed");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::RunnerInstanceClosed),
        "case=no-intent-after-state-trap"
    );
}

#[test]
fn guest_app_error_in_init_or_load_closes_before_state() {
    for (name, export) in [("init", RunnerExport::Init), ("load", RunnerExport::Load)] {
        let mut order = RunnerInvocationOrder::new();
        order.begin(export).expect("begin start export");
        order
            .finish(export, RunnerCompletion::AppError)
            .expect("finish start app error");
        assert_eq!(order.stage(), RunnerStage::Closed, "case={name}-closed");
        assert_eq!(
            order.begin(RunnerExport::State),
            Err(WasmRuntimeError::RunnerInstanceClosed),
            "case={name}-no-state"
        );
    }
}

#[test]
fn dead_runner_closes_component_guard() {
    let mut order = ready_runner();
    order.begin(RunnerExport::Intent).expect("begin intent");
    order.mark_dead();
    assert_eq!(order.active(), None, "case=active-cleared");
    assert_eq!(order.stage(), RunnerStage::Closed, "case=closed");
    assert_eq!(
        order.begin(RunnerExport::State),
        Err(WasmRuntimeError::RunnerInstanceClosed),
        "case=dead-closed"
    );
}

#[test]
fn state_has_no_app_error_completion() {
    let mut order = ready_runner();
    order.begin(RunnerExport::State).expect("begin state");
    assert_eq!(
        order.finish(RunnerExport::State, RunnerCompletion::AppError),
        Err(WasmRuntimeError::InvalidRunnerCompletion),
        "case=state-app-error"
    );
    assert_eq!(
        order.active(),
        Some(RunnerExport::State),
        "case=active-preserved"
    );
}

#[test]
fn stable_validation_error_codes_are_exact() {
    let cases = [
        (WasmRuntimeError::Decode, "wasm_runtime.decode"),
        (
            WasmRuntimeError::Bound {
                what: "state-bytes",
            },
            "wasm_runtime.bound",
        ),
        (
            WasmRuntimeError::NonEmptyInitParams,
            "wasm_runtime.nonempty_init_params",
        ),
        (WasmRuntimeError::EmptyMethod, "wasm_runtime.empty_method"),
        (
            WasmRuntimeError::InvalidMethodSegment,
            "wasm_runtime.invalid_method_segment",
        ),
        (
            WasmRuntimeError::InvalidWireMethod,
            "wasm_runtime.invalid_wire_method",
        ),
        (
            WasmRuntimeError::InvalidIdEncoding { field: "instance" },
            "wasm_runtime.invalid_id_encoding",
        ),
        (
            WasmRuntimeError::InvalidState(SyncStateError::Decode),
            "wasm_runtime.invalid_state",
        ),
    ];
    for (error, want) in cases {
        assert_eq!(error.code(), want, "case={want}");
    }
}

#[test]
fn stable_lifecycle_error_codes_are_exact() {
    let cases = [
        (
            WasmRuntimeError::InvocationBusy,
            "wasm_runtime.invocation_busy",
        ),
        (
            WasmRuntimeError::NoActiveInvocation,
            "wasm_runtime.no_active_invocation",
        ),
        (
            WasmRuntimeError::InvocationMismatch,
            "wasm_runtime.invocation_mismatch",
        ),
        (
            WasmRuntimeError::ViewerLoadRequired,
            "wasm_runtime.viewer_load_required",
        ),
        (
            WasmRuntimeError::RunnerStartRequired,
            "wasm_runtime.runner_start_required",
        ),
        (
            WasmRuntimeError::RunnerStartAlreadyUsed,
            "wasm_runtime.runner_start_already_used",
        ),
        (
            WasmRuntimeError::RunnerStartTransactionIncomplete,
            "wasm_runtime.runner_start_transaction_incomplete",
        ),
        (
            WasmRuntimeError::RunnerIntentStateRequired,
            "wasm_runtime.runner_intent_state_required",
        ),
        (
            WasmRuntimeError::RunnerIntentTransactionIncomplete,
            "wasm_runtime.runner_intent_transaction_incomplete",
        ),
        (
            WasmRuntimeError::InvalidRunnerCompletion,
            "wasm_runtime.invalid_runner_completion",
        ),
        (
            WasmRuntimeError::RunnerInstanceClosed,
            "wasm_runtime.runner_instance_closed",
        ),
    ];
    for (error, want) in cases {
        assert_eq!(error.code(), want, "case={want}");
    }
}

#[test]
fn app_intent_method_parses_valid_wire_methods() {
    let parsed = parse_app_intent_method(&format!("app.echo.{ID_A}.echo")).expect("valid");
    assert_eq!(
        parsed,
        AppIntentMethod {
            app_id: "echo".to_owned(),
            iid: lattice_workspace::InstanceId::new(ID_A).expect("valid id"),
            action: "echo".to_owned(),
        },
        "case=single-app-id"
    );

    let parsed =
        parse_app_intent_method(&format!("app.vendor2.sub_app.deep9.{ID_B}.run_1")).expect("valid");
    assert_eq!(parsed.app_id, "vendor2.sub_app.deep9", "case=multi-segment");
    assert_eq!(parsed.iid.as_str(), ID_B, "case=multi-segment");
    assert_eq!(parsed.action, "run_1", "case=multi-segment");

    let parsed = parse_app_intent_method(&format!("app.0.{ID_A}.0")).expect("valid");
    assert_eq!(parsed.app_id, "0", "case=digit-start");
    assert_eq!(parsed.action, "0", "case=digit-start");
}

#[test]
fn app_intent_method_rejects_structure_violations() {
    for (name, method) in [
        ("empty", String::new()),
        ("missing-action", format!("app.echo.{ID_A}")),
        ("missing-iid-and-action", "app.echo".to_owned()),
        ("namespace-only", "app".to_owned()),
        ("wrong-namespace", format!("test.echo.{ID_A}.run")),
        ("uppercase-namespace", format!("App.echo.{ID_A}.run")),
        ("leading-dot", format!(".app.echo.{ID_A}.run")),
        ("trailing-dot", format!("app.echo.{ID_A}.run.")),
        ("empty-middle-segment", format!("app..echo.{ID_A}.run")),
        ("double-dot-before-iid", format!("app.echo..{ID_A}.run")),
    ] {
        assert_eq!(
            parse_app_intent_method(&method),
            Err(WasmRuntimeError::InvalidWireMethod),
            "case={name}"
        );
    }
}

#[test]
fn app_intent_method_rejects_bad_app_id_grammar() {
    for (name, method) in [
        ("uppercase", format!("app.Echo.{ID_A}.run")),
        ("hyphen", format!("app.my-app.{ID_A}.run")),
        ("underscore-start", format!("app._echo.{ID_A}.run")),
        ("nonascii", format!("app.{id}.{ID_A}.run", id = "\u{e5}cho")),
        ("multi-uppercase", format!("app.echo.Core.{ID_A}.run")),
    ] {
        assert_eq!(
            parse_app_intent_method(&method),
            Err(WasmRuntimeError::InvalidMethodSegment),
            "case={name}"
        );
    }
}

#[test]
fn app_id_grammar_matches_pm7_app_id_placeholder() {
    for (name, app_id, want) in [
        ("one-segment", "echo", true),
        ("dotted", "dev.lattice.example", true),
        ("digit-start", "0.x_1", true),
        ("empty", "", false),
        ("empty-segment", "dev..example", false),
        ("trailing-dot", "dev.", false),
        ("uppercase", "Echo", false),
        ("hyphen", "my-app", false),
        ("underscore-start", "_echo", false),
    ] {
        assert_eq!(is_valid_app_id(app_id), want, "case={name}");
    }
}

#[test]
fn package_version_exposes_its_numeric_core() {
    let version = PackageVersion::new(1, 2, 3);
    assert_eq!(
        (version.major(), version.minor(), version.patch()),
        (1, 2, 3)
    );
}

#[test]
fn app_intent_method_rejects_invalid_iid() {
    for (name, iid) in [
        ("too-short", "0".repeat(31)),
        ("too-long", "0".repeat(33)),
        ("uppercase-hex", "A".repeat(32)),
        ("nonhex", "g".repeat(32)),
        ("underscore", "_".repeat(32)),
    ] {
        let method = format!("app.echo.{iid}.run");
        assert_eq!(
            parse_app_intent_method(&method),
            Err(WasmRuntimeError::InvalidIdEncoding { field: "iid" }),
            "case={name}"
        );
    }
}

#[test]
fn app_intent_method_validates_action_last() {
    let long_action = "a".repeat(MAX_METHOD_BYTES + 1);
    let method = format!("app.echo.{ID_A}.{long_action}");
    assert_eq!(
        parse_app_intent_method(&method),
        Err(WasmRuntimeError::Bound {
            what: "method-bytes"
        }),
        "case=over-bound-action"
    );
    let method = format!("app.echo.{ID_A}.Run");
    assert_eq!(
        parse_app_intent_method(&method),
        Err(WasmRuntimeError::InvalidMethodSegment),
        "case=uppercase-action"
    );
    let method = format!("app.echo.{ID_A}._run");
    assert_eq!(
        parse_app_intent_method(&method),
        Err(WasmRuntimeError::InvalidMethodSegment),
        "case=underscore-start-action"
    );
}

#[test]
fn app_intent_method_has_no_app_id_length_bound() {
    let long_id = "a".repeat(MAX_METHOD_BYTES * 4);
    let method = format!("app.{long_id}.{ID_A}.run");
    assert!(
        parse_app_intent_method(&method).is_ok(),
        "case=long-app-id-pm11-app-owned"
    );
}

#[test]
fn wit_v1_2_snapshot_and_world_metadata_are_exact() {
    use crate::{
        APP_WIT_1_2_0, APP_WIT_V1_2, DIR_LISTING_MAX_ENTRIES, MAX_ETAG_BYTES, RELPATH_MAX_BYTES,
        TEXT_READ_MAX_BYTES, V1_2_WIT_VERSION, World,
    };
    assert_eq!(APP_WIT_1_2_0, APP_WIT_V1_2);
    assert!(APP_WIT_V1_2.starts_with("package lattice:app@1.2.0;\n"));
    let base_1_1 =
        crate::APP_WIT_V1_1.replace("package lattice:app@1.1.0;", "package lattice:app@1.2.0;");
    for addition in [
        "enum entry-kind { file, dir, symlink }",
        "record entry {",
        "record dir-listing {",
        "enum fs-error { not-found, denied, too-large, io }",
        "interface fs-host {",
        "read-dir: func(path: string) -> result<dir-listing, fs-error>;",
        "stat: func(path: string) -> result<entry, fs-error>;",
        "read-text: func(path: string) -> result<string, fs-error>;",
    ] {
        assert!(
            APP_WIT_V1_2.contains(addition),
            "missing declaration: {addition}"
        );
    }
    assert!(
        APP_WIT_V1_2.contains("world runner {\n    use types.{proc-event};\n    import process-host;\n    import fs-host;\n")
    );
    let viewer = APP_WIT_V1_2
        .split("world viewer {")
        .nth(1)
        .and_then(|rest| rest.split("world runner {").next())
        .expect("viewer world present");
    assert!(!viewer.contains("fs-host"), "viewer world has no fs import");
    assert!(
        base_1_1.lines().all(|line| APP_WIT_V1_2.contains(line)),
        "1.2 is additive over 1.1"
    );
    assert_eq!(
        World::Runner.required_exports_v1_2(),
        World::Runner.required_exports_for(crate::V1_1_WIT_VERSION)
    );
    assert_eq!(
        World::Viewer.required_exports_for(V1_2_WIT_VERSION),
        World::Viewer.required_exports_v1_2()
    );
    assert!(!PackageVersion::new(1, 1, 9).uses_v1_2_worlds());
    assert!(PackageVersion::new(1, 2, 0).uses_v1_2_worlds());
    assert!(PackageVersion::new(1, 5, 0).uses_v1_2_worlds());
    assert!(!PackageVersion::new(2, 0, 0).uses_v1_2_worlds());
    let bounds = [
        ("relpath", RELPATH_MAX_BYTES, 4096),
        ("dir-listing", DIR_LISTING_MAX_ENTRIES, 1024),
        ("text-read", TEXT_READ_MAX_BYTES, 1_048_576),
        ("etag", MAX_ETAG_BYTES, 256),
    ];
    for (name, got, want) in bounds {
        assert_eq!(got, want, "case={name}");
    }
}

#[test]
fn wit_v1_1_snapshot_and_world_metadata_are_exact() {
    use crate::{APP_WIT_1_1_0, APP_WIT_V1_1, V1_1_WIT_VERSION, World};
    assert_eq!(APP_WIT_1_1_0, APP_WIT_V1_1);
    assert!(APP_WIT_V1_1.starts_with("package lattice:app@1.1.0;\n"));
    for declaration in [
        "record proc-ref { proc: u64, epoch: u64 }",
        "enum signal { hup, int, term, kill, quit, usr1, usr2, cont, stop }",
        "variant exit-status { code(s32), signal(s32) }",
        "enum proc-error {",
        "interface process-host {",
        "interface settings-host {",
        "interface effects-host {",
        "interface query-host {",
        "export settings-changed: func() -> result<_, string>;",
        "export query-result: func(method: string, response: option<list<u8>>) -> result<_, string>;",
        "export state-delta: func() -> list<u8>;",
        "export process-event: func(event: proc-event) -> result<_, string>;",
        "export query: func(method: string, payload: list<u8>) -> result<list<u8>, string>;",
    ] {
        assert!(
            APP_WIT_V1_1.contains(declaration),
            "missing declaration: {declaration}"
        );
    }
    assert_eq!(
        World::Viewer.required_exports_v1_1(),
        &["settings-changed", "query-result"]
    );
    assert_eq!(
        World::Runner.required_exports_v1_1(),
        &["state-delta", "process-event", "query"]
    );
    assert_eq!(
        World::Runner.required_exports_for(V1_1_WIT_VERSION),
        &[
            "init",
            "load",
            "intent",
            "state",
            "state-delta",
            "process-event",
            "query"
        ]
    );
    assert!(!PackageVersion::new(1, 0, 9).uses_v1_1_worlds());
    assert!(PackageVersion::new(1, 1, 0).uses_v1_1_worlds());
    assert!(PackageVersion::new(1, 4, 0).uses_v1_1_worlds());
    assert!(!PackageVersion::new(2, 0, 0).uses_v1_1_worlds());
}

#[expect(
    clippy::too_many_lines,
    reason = "table-driven PR-40 contract coverage reads best as one test"
)]
#[test]
fn process_types_and_canonical_events_follow_pr_40() {
    use crate::{
        ExitStatus, MAX_PROCESS_EVENT_BYTES, PROC_OUTPUT_CHUNK_MAX_BYTES, ProcExit, ProcOutput,
        ProcRef, ProcResize, ProcessError, ProcessEvent, Signal, Size, decode_process_event,
        encode_process_event, validate_process_event, validate_process_write,
    };
    let proc2 = ProcRef::try_new(2, 3).expect("valid ref");
    assert_eq!(proc2.proc(), 2);
    assert_eq!(proc2.epoch(), 3);
    assert_eq!(proc2.validate(), Ok(()));
    assert!(matches!(
        ProcRef::try_new(0, 1),
        Err(WasmRuntimeError::InvalidProcessRef { field: "proc" })
    ));
    assert!(matches!(
        ProcRef::try_new(1, 0),
        Err(WasmRuntimeError::InvalidProcessRef { field: "epoch" })
    ));
    assert_eq!(
        ProcRef::unchecked(0, 1).validate(),
        Err(WasmRuntimeError::InvalidProcessRef { field: "proc" })
    );
    let size = Size::try_new(80, 24).expect("valid size");
    assert_eq!((size.cols(), size.rows()), (80, 24));
    assert_eq!(size.validate(), Ok(()));
    assert_eq!(Size::try_new(0, 1), Err(WasmRuntimeError::SizeOutOfRange));
    assert_eq!(
        Size::try_new(crate::MAX_PTY_COLS, crate::MAX_PTY_ROWS)
            .expect("bound valid")
            .validate(),
        Ok(())
    );
    assert_eq!(encode_process_event(&ProcessEvent::Gap), [3]);
    let output = ProcOutput::try_new(proc2, vec![1, 2]).expect("valid output");
    let exit_code = ProcExit::try_new(proc2, ExitStatus::Code(7)).expect("valid exit");
    let exit_signal = ProcExit::try_new(proc2, ExitStatus::Signal(9)).expect("valid exit");
    let resize = ProcResize::try_new(proc2, size).expect("valid resize");
    let events = [
        ("output", ProcessEvent::Output(output.clone())),
        ("exit-code", ProcessEvent::Exit(exit_code)),
        ("exit-signal", ProcessEvent::Exit(exit_signal)),
        ("resize", ProcessEvent::Resize(resize)),
        ("gap", ProcessEvent::Gap),
    ];
    for (name, event) in events {
        let bytes = encode_process_event(&event);
        assert_eq!(decode_process_event(&bytes), Ok(event), "case={name}");
        assert!(bytes.len() <= MAX_PROCESS_EVENT_BYTES, "case={name}");
    }
    let mut trailing = encode_process_event(&ProcessEvent::Gap);
    trailing.push(0);
    assert_eq!(
        decode_process_event(&trailing),
        Err(WasmRuntimeError::Decode)
    );
    assert!(matches!(
        ProcOutput::try_new(
            ProcRef::try_new(1, 1).expect("ref"),
            vec![0; PROC_OUTPUT_CHUNK_MAX_BYTES + 1]
        ),
        Err(WasmRuntimeError::Bound { .. })
    ));
    assert!(matches!(
        ProcResize::try_new(
            ProcRef::try_new(1, 1).expect("ref"),
            Size::try_new(1, 1).expect("size")
        )
        .map(|resize| validate_process_event(&ProcessEvent::Resize(resize))),
        Ok(Ok(()))
    ));
    assert_eq!(Size::try_new(0, 0), Err(WasmRuntimeError::SizeOutOfRange));
    assert_eq!(
        validate_process_write(&vec![0; crate::MAX_INTENT_BYTES]),
        Ok(())
    );
    assert!(matches!(
        validate_process_write(&vec![0; crate::MAX_INTENT_BYTES + 1]),
        Err(WasmRuntimeError::Bound { .. })
    ));
    assert_eq!(output.proc(), proc2);
    assert_eq!(output.bytes(), [1, 2]);
    assert_eq!(output.into_bytes(), vec![1, 2]);
    assert_eq!(exit_code.proc(), proc2);
    assert_eq!(exit_code.status(), ExitStatus::Code(7));
    assert_eq!(resize.proc(), proc2);
    assert_eq!(resize.size(), size);
    let names = [
        (ProcessError::NoGrant, "no_grant"),
        (ProcessError::UnknownTemplate, "unknown_template"),
        (ProcessError::InvalidTemplate, "invalid_template"),
        (ProcessError::UnknownProc, "unknown_proc"),
        (ProcessError::StaleEpoch, "stale_epoch"),
        (ProcessError::SizeOutOfRange, "size_out_of_range"),
        (ProcessError::WriteTooLarge, "write_too_large"),
        (ProcessError::InputFull, "input_full"),
        (ProcessError::SpawnFailed, "spawn_failed"),
        (ProcessError::LimitReached, "limit_reached"),
        (ProcessError::Closing, "closing"),
        (ProcessError::ProcessGone, "process_gone"),
    ];
    for (error, name) in names {
        assert_eq!(error.as_str(), name);
        assert_eq!(error.to_string(), name);
    }
    assert_eq!(Signal::Hup as u8, 0);
    assert_eq!(Signal::Stop as u8, 8);
}

#[test]
fn capability_call_validation_enforces_bounds_and_canonical_payloads() {
    use crate::{
        MAX_EFFECT_PAYLOAD_BYTES, NotifyEffect, encode_notify, encode_string, validate_effect_call,
        validate_query_call, validate_query_response, validate_settings_snapshot_bytes,
        validate_state_delta_bytes,
    };
    assert_eq!(
        validate_effect_call("write_clipboard", &encode_string("hello")),
        Ok(())
    );
    assert_eq!(
        validate_effect_call("open", &encode_string("https://x")),
        Ok(())
    );
    let notify = NotifyEffect::try_new("t".to_owned(), "b".to_owned()).expect("notify valid");
    assert_eq!(
        (notify.title(), notify.body()),
        ("t", "b"),
        "case=notify-getters"
    );
    assert_eq!(
        validate_effect_call("notify", &encode_notify(&notify)),
        Ok(())
    );
    let mut trailing = encode_string("x");
    trailing.push(0);
    assert_eq!(validate_effect_call("bogus", &[]), Err("unknown-effect"));
    assert_eq!(
        validate_effect_call("open", &trailing),
        Err("invalid-effect-payload")
    );
    assert_eq!(
        validate_effect_call("open", &vec![0; MAX_EFFECT_PAYLOAD_BYTES + 1]),
        Err("effect-payload-too-large")
    );
    assert_eq!(validate_query_call("echo", b""), Ok(()));
    assert!(validate_query_call("bad.method", b"").is_err());
    assert!(validate_query_call("echo", &vec![0; crate::MAX_INTENT_BYTES + 1]).is_err());
    assert_eq!(
        validate_query_response(&vec![0; crate::MAX_QUERY_RESPONSE_BYTES]),
        Ok(())
    );
    assert!(validate_query_response(&vec![0; crate::MAX_QUERY_RESPONSE_BYTES + 1]).is_err());
    assert!(validate_settings_snapshot_bytes(&vec![0; crate::MAX_SETTINGS_SNAPSHOT_BYTES]).is_ok());
    assert!(
        validate_settings_snapshot_bytes(&vec![0; crate::MAX_SETTINGS_SNAPSHOT_BYTES + 1]).is_err()
    );
    assert!(validate_state_delta_bytes(&vec![0; crate::MAX_SNAPSHOT_BYTES]).is_ok());
    assert!(validate_state_delta_bytes(&vec![0; crate::MAX_SNAPSHOT_BYTES + 1]).is_err());
}

#[test]
fn effect_call_parsing_returns_typed_calls_and_rejects_invalid_input() {
    use crate::{
        EffectCall, MAX_EFFECT_PAYLOAD_BYTES, NotifyEffect, encode_notify, encode_string,
        parse_effect_call,
    };
    let notify = NotifyEffect::try_new("t".to_owned(), "b".to_owned()).expect("notify valid");
    let mut trailing = encode_string("x");
    trailing.push(0);
    assert_eq!(
        parse_effect_call("write_clipboard", &encode_string("hello")),
        Ok(EffectCall::WriteClipboard("hello".to_owned()))
    );
    assert_eq!(
        parse_effect_call("open", &encode_string("https://x")),
        Ok(EffectCall::Open("https://x".to_owned()))
    );
    assert_eq!(
        parse_effect_call("notify", &encode_notify(&notify)),
        Ok(EffectCall::Notify(notify)),
        "case=notify"
    );
    assert_eq!(
        parse_effect_call("bogus", &[]),
        Err("unknown-effect"),
        "case=unknown"
    );
    assert_eq!(
        parse_effect_call("open", &trailing),
        Err("invalid-effect-payload"),
        "case=malformed"
    );
    assert_eq!(
        parse_effect_call("open", &vec![0; MAX_EFFECT_PAYLOAD_BYTES + 1]),
        Err("effect-payload-too-large"),
        "case=over-bound"
    );
}

#[test]
fn runner_order_guard_supports_1_1_replay_process_events() {
    use crate::{RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage};
    let mut order = RunnerInvocationOrder::new();
    assert!(!order.replay_enabled());
    assert_eq!(order.enable_replay(), Ok(()));
    assert!(order.replay_enabled());
    order.begin(RunnerExport::Init).expect("init begins");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("init finishes");
    assert_eq!(order.stage(), RunnerStage::StartExportSucceeded);
    order
        .begin(RunnerExport::ProcessEvent)
        .expect("replay process event allowed");
    order
        .finish(RunnerExport::ProcessEvent, RunnerCompletion::Success)
        .expect("replay event finishes");
    order
        .begin(RunnerExport::ProcessEvent)
        .expect("second replay event allowed");
    order
        .finish(RunnerExport::ProcessEvent, RunnerCompletion::AppError)
        .expect("replay app error closes");
    assert_eq!(order.stage(), RunnerStage::Closed);
}

#[test]
fn runner_order_guard_supports_1_1_process_event_and_intent_delta() {
    use crate::{
        RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage, WasmRuntimeError,
    };
    let mut order = RunnerInvocationOrder::new();
    order.begin(RunnerExport::Init).expect("init");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("init finish");
    order.begin(RunnerExport::State).expect("state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("state finish");
    order.start_transaction_succeeded().expect("start succeeds");
    for export in [RunnerExport::ProcessEvent, RunnerExport::Intent] {
        order.begin(export).expect("transaction export begins");
        order
            .finish(export, RunnerCompletion::Success)
            .expect("transaction export finishes");
        assert_eq!(order.stage(), RunnerStage::IntentCompleted);
        order.begin(RunnerExport::State).expect("post-state");
        order
            .finish(RunnerExport::State, RunnerCompletion::Success)
            .expect("post-state finishes");
        assert_eq!(order.stage(), RunnerStage::IntentStateRead);
        order.begin(RunnerExport::StateDelta).expect("delta begins");
        order
            .finish(RunnerExport::StateDelta, RunnerCompletion::Success)
            .expect("delta finishes");
        assert_eq!(order.stage(), RunnerStage::IntentDeltaRead);
        assert_eq!(
            order.begin(RunnerExport::StateDelta),
            Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
        );
        match export {
            RunnerExport::ProcessEvent => {
                order
                    .finish_process_event_transaction()
                    .expect("event closes");
            }
            RunnerExport::Intent => {
                order.finish_intent_transaction().expect("intent closes");
            }
            _ => unreachable!(),
        }
        assert_eq!(order.stage(), RunnerStage::Ready);
    }
}

#[test]
fn runner_order_guard_rejects_query_delta_and_wrong_boundary() {
    use crate::{
        RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage, WasmRuntimeError,
    };
    let mut order = RunnerInvocationOrder::new();
    order.begin(RunnerExport::Init).expect("init");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("init finish");
    order.begin(RunnerExport::State).expect("state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("state finish");
    order.start_transaction_succeeded().expect("start succeeds");
    order.begin(RunnerExport::Query).expect("query begins");
    order
        .finish(RunnerExport::Query, RunnerCompletion::Success)
        .expect("query finishes");
    order.begin(RunnerExport::State).expect("query state");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("query state finishes");
    assert_eq!(
        order.begin(RunnerExport::StateDelta),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
    );
    assert_eq!(
        order.finish_intent_transaction(),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
    );
    order
        .finish_query_transaction()
        .expect("query boundary closes");
    assert_eq!(order.stage(), RunnerStage::Ready);
    assert_eq!(
        order.finish_query_transaction(),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
    );
}

#[test]
fn viewer_order_guard_supports_1_1_settings_and_query_result() {
    use crate::{ViewerExport, ViewerInvocationOrder};
    let mut order = ViewerInvocationOrder::new();
    assert_eq!(
        order.begin(ViewerExport::SettingsChanged),
        Err(WasmRuntimeError::ViewerLoadRequired)
    );
    order.begin(ViewerExport::Load).expect("load begins");
    order.finish_ok(ViewerExport::Load).expect("load finishes");
    order
        .begin(ViewerExport::SettingsChanged)
        .expect("settings-changed begins");
    order
        .finish_ok(ViewerExport::SettingsChanged)
        .expect("settings-changed finishes");
    order
        .begin(ViewerExport::QueryResult)
        .expect("query-result begins");
    order
        .finish_err(ViewerExport::QueryResult)
        .expect("query-result finishes with error");
}

#[test]
fn wit_v1_3_snapshot_and_async_world_metadata_are_exact() {
    use crate::{APP_WIT_1_3_0, APP_WIT_V1_3, V1_3_WIT_VERSION, World};
    assert_eq!(APP_WIT_1_3_0, APP_WIT_V1_3);
    assert!(APP_WIT_V1_3.starts_with("package lattice:app@1.3.0;\n"));
    for declaration in [
        "enum fs-error { not-found, denied, too-large, io, exists, changed, not-empty }",
        "enum open-mode { read, write, read-write }",
        "enum seek-whence { start, current, end }",
        "enum remove-mode { trash, permanent }",
        "enum net-error { denied, invalid-target, dns, connect-failed, closed, too-large, io }",
        "interface fs-async-host {",
        "interface net-host {",
        "resource file {",
        "resource tcp-stream {",
        "export init: async func(params: list<u8>) -> result<_, string>;",
        "export query: async func(method: string, payload: list<u8>) -> result<list<u8>, string>;",
        "import fs-async-host;",
        "import net-host;",
    ] {
        assert!(
            APP_WIT_V1_3.contains(declaration),
            "missing declaration: {declaration}"
        );
    }
    assert!(!APP_WIT_V1_3.contains("import fs-host;"));
    assert_eq!(
        World::Runner.required_exports_for(V1_3_WIT_VERSION),
        World::Runner.required_exports_v1_2()
    );
    assert!(V1_3_WIT_VERSION.uses_v1_3_worlds());
    assert!(!crate::V1_2_WIT_VERSION.uses_v1_3_worlds());
}

#[test]
fn wit_v1_4_snapshot_and_world_metadata_are_exact() {
    use crate::{APP_WIT_1_4_0, APP_WIT_V1_4, V1_4_WIT_VERSION, World};
    assert_eq!(APP_WIT_1_4_0, APP_WIT_V1_4);
    assert!(APP_WIT_V1_4.starts_with("package lattice:app@1.4.0;\n"));
    for declaration in [
        "enum timer-error { denied, invalid-duration, limit-reached }",
        "interface timer-host {",
        "sleep: async func(duration-ms: u64) -> result<_, timer-error>;",
        "now-monotonic-ms: func() -> u64;",
        "now-wall-ms: func() -> u64;",
        "import timer-host;",
        "export tick: async func() -> result<_, string>;",
    ] {
        assert!(
            APP_WIT_V1_4.contains(declaration),
            "missing declaration: {declaration}"
        );
    }
    assert_eq!(
        World::Runner.required_exports_for(V1_4_WIT_VERSION),
        World::Runner.required_exports_v1_4()
    );
    assert_eq!(
        World::Runner.required_exports_v1_4(),
        &[
            "init",
            "load",
            "intent",
            "tick",
            "state",
            "state-delta",
            "process-event",
            "query",
        ]
    );
    assert_eq!(
        World::Viewer.required_exports_for(V1_4_WIT_VERSION),
        World::Viewer.required_exports_v1_2()
    );
    assert!(V1_4_WIT_VERSION.uses_v1_4_worlds());
    assert!(!crate::V1_3_WIT_VERSION.uses_v1_4_worlds());
}

#[test]
fn timer_stage_matrix_and_port_object_safety() {
    use crate::{ExportStage, TimerError, TimerGrant, TimerPolicy, TimerPort};
    let policy = TimerPolicy::try_new(250, 2).expect("valid policy");
    let grant = TimerGrant::new(policy);
    assert_eq!(grant.policy(), policy);
    assert_eq!(TimerError::Denied.as_str(), "denied");
    assert_eq!(TimerError::InvalidDuration.as_str(), "invalid-duration");
    assert_eq!(TimerError::LimitReached.as_str(), "limit-reached");

    assert_eq!(ExportStage::from_runner_export(None), ExportStage::Idle);
    assert_eq!(
        ExportStage::from_runner_export(Some(RunnerExport::Tick)),
        ExportStage::Tick
    );
    assert!(ExportStage::Tick.allows_fs_read() && ExportStage::Tick.allows_fs_write());
    assert!(ExportStage::Tick.allows_net() && ExportStage::Tick.allows_timer_sleep());
    assert!(ExportStage::Tick.allows_timer_clock() && ExportStage::Tick.allows_process_host());
    assert!(ExportStage::Query.allows_fs_read() && ExportStage::Query.allows_timer_clock());
    assert!(!ExportStage::Query.allows_fs_write() && !ExportStage::Query.allows_net());
    assert!(!ExportStage::Query.allows_timer_sleep() && ExportStage::Query.allows_process_host());

    struct StubTimer;
    impl TimerPort for StubTimer {
        fn now_monotonic_ms(&self) -> u64 {
            10
        }
        fn now_wall_ms(&self) -> u64 {
            20
        }
        fn sleep(
            &self,
            _duration_ms: u64,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), TimerError>> + Send + '_>>
        {
            Box::pin(async { Ok(()) })
        }
    }
    let port: &dyn TimerPort = &StubTimer;
    assert_eq!((port.now_monotonic_ms(), port.now_wall_ms()), (10, 20));
}

#[test]
fn timer_grant_enforces_stage_floor_limit_and_revocation() {
    use crate::{
        ExportStage, TIMER_DEFAULT_MAX_ACTIVE, TIMER_MIN_INTERVAL_FLOOR_MS, TimerError, TimerGrant,
        TimerPolicy,
    };
    assert_eq!(TIMER_MIN_INTERVAL_FLOOR_MS, 100);
    assert_eq!(TIMER_DEFAULT_MAX_ACTIVE, 16);
    assert!(TimerPolicy::try_new(99, 1).is_err());
    assert!(TimerPolicy::try_new(100, 0).is_err());

    let mut grant = TimerGrant::new(TimerPolicy::try_new(250, 2).expect("valid policy"));
    for denied in [
        ExportStage::Query,
        ExportStage::State,
        ExportStage::StateDelta,
        ExportStage::Idle,
    ] {
        assert_eq!(grant.begin_sleep(denied, 250), Err(TimerError::Denied));
    }
    for stage in [
        ExportStage::Init,
        ExportStage::Load,
        ExportStage::Intent,
        ExportStage::Tick,
        ExportStage::ProcessEvent,
        ExportStage::Query,
    ] {
        assert_eq!(grant.check_clock(stage), Ok(()));
    }
    for denied in [
        ExportStage::State,
        ExportStage::StateDelta,
        ExportStage::Idle,
    ] {
        assert_eq!(grant.check_clock(denied), Err(TimerError::Denied));
    }

    assert_eq!(
        grant.begin_sleep(ExportStage::Tick, 249),
        Err(TimerError::InvalidDuration)
    );
    assert_eq!(grant.begin_sleep(ExportStage::Tick, 250), Ok(()));
    assert_eq!(grant.begin_sleep(ExportStage::Intent, 300), Ok(()));
    assert_eq!(grant.active_sleeps(), 2);
    assert_eq!(
        grant.begin_sleep(ExportStage::Tick, 250),
        Err(TimerError::LimitReached)
    );
    grant.finish_sleep();
    assert_eq!(grant.active_sleeps(), 1);
    assert_eq!(grant.begin_sleep(ExportStage::Tick, 250), Ok(()));

    grant.revoke();
    assert!(grant.is_revoked());
    assert_eq!(
        grant.begin_sleep(ExportStage::Intent, 250),
        Err(TimerError::Denied)
    );
    assert_eq!(
        grant.check_clock(ExportStage::Query),
        Err(TimerError::Denied)
    );
}

#[test]
fn runner_order_guard_supports_v1_4_tick_transaction() {
    let mut order = RunnerInvocationOrder::new();
    order.begin(RunnerExport::Init).expect("init begins");
    order
        .finish(RunnerExport::Init, RunnerCompletion::Success)
        .expect("init finishes");
    order.begin(RunnerExport::State).expect("state begins");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("state finishes");
    order
        .start_transaction_succeeded()
        .expect("start transaction succeeds");

    order.begin(RunnerExport::Tick).expect("tick begins");
    assert_eq!(
        order.begin(RunnerExport::Intent),
        Err(WasmRuntimeError::InvocationBusy)
    );
    order
        .finish(RunnerExport::Tick, RunnerCompletion::Success)
        .expect("tick finishes");
    assert_eq!(
        order.begin(RunnerExport::Tick),
        Err(WasmRuntimeError::RunnerIntentStateRequired)
    );
    order.begin(RunnerExport::State).expect("state begins");
    order
        .finish(RunnerExport::State, RunnerCompletion::Success)
        .expect("state finishes");
    order
        .begin(RunnerExport::StateDelta)
        .expect("tick allows state-delta like intent");
    order
        .finish(RunnerExport::StateDelta, RunnerCompletion::Success)
        .expect("state-delta finishes");
    assert_eq!(
        order.finish_intent_transaction(),
        Err(WasmRuntimeError::RunnerIntentTransactionIncomplete)
    );
    order
        .finish_tick_transaction()
        .expect("tick transaction closes");
    assert_eq!(order.stage(), RunnerStage::Ready);
}
