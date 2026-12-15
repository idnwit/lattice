//! Crash isolation on one worker host (R5 exit check 2): the real demo
//! runner and the test-only crash fixture runner share one `AppHost` and one
//! production-limit `WasmEngine`. A crashing fixture reaches phase `failed`
//! after exactly `MAX_CONSECUTIVE_RUNNER_FAILURES` charged transactions
//! (WR-53, WR-55); the demo keeps answering (WR-24).
#![expect(
    clippy::expect_used,
    reason = "deterministic test harness failures are test failures"
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use lattice_app_host::{AppHost, AppPackage, InstancePhase};
use lattice_demo_package::{
    APP_ID, CANONICAL_PACKAGE_ID, RUNNER_COMPONENT, SCHEMA_VERSION, demo_registry,
};
use lattice_sync_state::{Node, Registry};
use lattice_wasm_engine::{EngineLimits, WasmEngine};
use lattice_wasm_runtime::{IntentResult, MAX_CALL_TIME_MS, MAX_CONSECUTIVE_RUNNER_FAILURES};
use lattice_workspace::{INSTANCES_STREAM, InstanceId, instance_state_stream_name};

/// Test-only crash runner; see `fixtures/README.md`.
const CRASH_RUNNER: &[u8] = include_bytes!("fixtures/bin/crash-runner.component.wasm");
const CRASH_APP: &str = "dev.lattice.crash";
const DEMO_IID: &str = "00000000000000000000000000000001";
const CRASH_IID: &str = "00000000000000000000000000000002";

/// Wall-clock slack per charged transaction on top of `MAX_CALL_TIME_MS`.
const SLACK_MS: u64 = 500;

fn iid(text: &str) -> InstanceId {
    InstanceId::new(text).expect("valid iid")
}

fn method(app: &str, iid: &str, action: &str) -> String {
    format!("app.{app}.{iid}.{action}")
}

/// One host with the production WR-23 limits, the demo, and the fixture.
fn shared_host() -> AppHost {
    let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
    let demo = engine
        .compile_runner(RUNNER_COMPONENT)
        .expect("demo runner");
    let crash = engine.compile_runner(CRASH_RUNNER).expect("crash runner");
    let mut host = AppHost::new().expect("host");
    host.register_package(AppPackage {
        app_id: APP_ID.to_owned(),
        package_id: CANONICAL_PACKAGE_ID.to_owned(),
        schema_version: SCHEMA_VERSION,
        registry: demo_registry,
        runner_factory: Arc::new(demo),
        process_using: false,
        queries: Vec::new(),
    })
    .expect("demo package");
    host.register_package(AppPackage {
        app_id: CRASH_APP.to_owned(),
        package_id: "dev.lattice.crash@0".to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(crash),
        process_using: false,
        queries: Vec::new(),
    })
    .expect("crash package");
    host.start_instance(APP_ID, iid(DEMO_IID), 1)
        .expect("demo start");
    host.start_instance(CRASH_APP, iid(CRASH_IID), 1)
        .expect("crash start");
    host
}

fn demo_count(host: &AppHost) -> Option<Node> {
    match host
        .owner()
        .state(&instance_state_stream_name(&iid(DEMO_IID)))
    {
        Some(Node::Object(object)) => object.fields.get("count").cloned(),
        _ => None,
    }
}

fn directory_phase(host: &AppHost, text: &str) -> Option<Node> {
    let Some(Node::Map(records)) = host.owner().state(INSTANCES_STREAM) else {
        return None;
    };
    match records.get(text) {
        Some(Node::Object(record)) => record.fields.get("phase").cloned(),
        _ => None,
    }
}

/// Arms one crash mode, fires it, and checks the WR-55 end state of the
/// fixture plus the untouched demo. Returns the wall time of the crash.
fn crash_leaves_demo_live(mode: &str) -> Duration {
    let mut host = shared_host();
    let crash = |action: &str| method(CRASH_APP, CRASH_IID, action);
    let arm = format!("arm_{mode}");
    assert_eq!(
        host.handle_intent_method(&crash(&arm), &[]),
        Some(IntentResult::Ok),
        "case={mode} arm commits"
    );

    let started = Instant::now();
    // The crash intent and every recovery `load` fail with the same class.
    assert_eq!(
        host.handle_intent_method(&crash("crash"), &[]),
        None,
        "case={mode} crash resets"
    );
    let elapsed = started.elapsed();

    let status = host.instance_status(CRASH_IID).expect("crash instance");
    assert_eq!(status.phase, InstancePhase::Failed, "case={mode}");
    assert_eq!(
        status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES,
        "case={mode} exactly the budget is charged"
    );
    assert!(!status.has_live_runner, "case={mode}");
    assert_eq!(
        directory_phase(&host, CRASH_IID),
        Some(Node::string("failed")),
        "case={mode} failed is committed"
    );
    assert_eq!(
        host.handle_intent_method(&crash("crash"), &[]),
        None,
        "case={mode} a failed instance refuses intents"
    );
    let status = host.instance_status(CRASH_IID).expect("crash instance");
    assert_eq!(
        status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES,
        "case={mode} no re-instantiation after failed"
    );

    let demo = method(APP_ID, DEMO_IID, "increment");
    assert_eq!(
        host.handle_intent_method(&demo, &[]),
        Some(IntentResult::Ok),
        "case={mode} demo answers"
    );
    assert_eq!(demo_count(&host), Node::number(1.0).ok(), "case={mode}");
    let status = host.instance_status(DEMO_IID).expect("demo instance");
    assert_eq!(status.phase, InstancePhase::Running, "case={mode}");
    assert_eq!(status.failure_count, 0, "case={mode}");
    assert_eq!(
        directory_phase(&host, DEMO_IID),
        Some(Node::string("running")),
        "case={mode}"
    );
    elapsed
}

/// Every charged transaction ends within the WR-23 backstop plus slack.
fn assert_bounded(mode: &str, elapsed: Duration) {
    let per_call = MAX_CALL_TIME_MS + SLACK_MS;
    let bound = Duration::from_millis(per_call * u64::from(MAX_CONSECUTIVE_RUNNER_FAILURES));
    assert!(
        elapsed < bound,
        "case={mode} elapsed={elapsed:?} bound={bound:?}"
    );
}

#[test]
fn trap_in_one_instance_leaves_other_live() {
    let elapsed = crash_leaves_demo_live("panic");
    assert_bounded("panic", elapsed);
}

#[test]
fn runaway_loop_is_bounded_and_fails_only_its_instance() {
    let elapsed = crash_leaves_demo_live("loop");
    assert_bounded("loop", elapsed);
    // WR-25: fuel is the deterministic bound. An attempt stopped by the
    // wall-clock backstop lasts at least `MAX_CALL_TIME_MS`, so a total
    // under the budget times that proves fuel stopped the loop first.
    let backstop_only =
        Duration::from_millis(MAX_CALL_TIME_MS * u64::from(MAX_CONSECUTIVE_RUNNER_FAILURES));
    assert!(
        elapsed < backstop_only,
        "case=fuel-before-backstop elapsed={elapsed:?}"
    );
}

#[test]
fn memory_growth_past_the_cap_fails_only_its_instance() {
    let elapsed = crash_leaves_demo_live("grow");
    assert_bounded("grow", elapsed);
}
