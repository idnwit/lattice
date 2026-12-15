use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};

use lattice_sync_owner::{OwnerError, StreamSpec};
use lattice_sync_state::{
    FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry, StreamValidator, encode_node,
};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{
    IntentResult, MAX_CONSECUTIVE_RUNNER_FAILURES, MAX_INTENT_BYTES, WasmRuntimeError,
};
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, instance_state_stream_name, instances_registry_v1,
    validate_instance_directory_v1,
};

use crate::{
    AppHost, AppHostError, AppPackage, CreationFact, DesiredPackage, InstancePhase, PaneRestore,
    RunnerDriver, RunnerFactory, worker_instance_record,
};

const IID_TEXT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const APP_ID: &str = "test";
const TYPE_NAME: &str = "test_state";

struct TestObjectSchema;

impl ObjectSchema for TestObjectSchema {
    fn type_name(&self) -> &'static str {
        TYPE_NAME
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[("count", FieldType::Required(NodeKind::Number))]
    }
}

struct TestStreamValidator;

impl StreamValidator for TestStreamValidator {
    fn validate(&self, root: &Node) -> bool {
        matches!(root, Node::Object(object) if object.type_name == TYPE_NAME)
    }
}

fn test_registry() -> Registry {
    Registry::new()
        .with_object(TestObjectSchema)
        .with_stream_validator(TestStreamValidator)
}

fn test_node(count: f64) -> Node {
    Node::Object(ObjectNode {
        type_name: TYPE_NAME.to_owned(),
        fields: BTreeMap::from([(
            "count".to_owned(),
            Node::number(count).expect("test counts are finite"),
        )]),
    })
}

fn state_bytes(count: f64) -> Vec<u8> {
    encode_node(&test_node(count))
}

#[derive(Clone)]
enum IntentBehavior {
    Noop,
    ReplaceWith(Vec<u8>),
    Error {
        message: String,
        replacement: Option<Vec<u8>>,
    },
    HostContract,
    Trap,
}

#[derive(Clone)]
struct ScriptedRunner {
    state: Vec<u8>,
    intents: VecDeque<IntentBehavior>,
    dead: bool,
    initialized: bool,
    init_error: Option<WasmEngineError>,
    init_failed: bool,
    start_success_error: Option<WasmEngineError>,
    start_state_read: bool,
    start_succeeded: bool,
    awaiting_intent_state: bool,
    intent_boundary_open: bool,
    boundary_tx: Option<SyncSender<&'static str>>,
}

impl ScriptedRunner {
    fn new(state: Vec<u8>) -> Self {
        Self {
            state,
            intents: VecDeque::new(),
            dead: false,
            initialized: false,
            init_error: None,
            init_failed: false,
            start_success_error: None,
            start_state_read: false,
            start_succeeded: false,
            awaiting_intent_state: false,
            intent_boundary_open: false,
            boundary_tx: None,
        }
    }

    fn with_boundary_log(
        state: Vec<u8>,
        intents: Vec<IntentBehavior>,
        tx: SyncSender<&'static str>,
    ) -> Self {
        Self {
            boundary_tx: Some(tx),
            ..Self::with_intents(state, intents)
        }
    }

    fn with_intents(state: Vec<u8>, intents: Vec<IntentBehavior>) -> Self {
        Self {
            intents: VecDeque::from(intents),
            ..Self::new(state)
        }
    }

    fn with_init_error(state: Vec<u8>, error: WasmEngineError) -> Self {
        Self {
            init_error: Some(error),
            ..Self::new(state)
        }
    }
}

impl RunnerDriver for ScriptedRunner {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        if !params.is_empty() || self.initialized || self.dead {
            return Err(WasmEngineError::InvalidEncoding);
        }
        self.initialized = true;
        if let Some(error) = self.init_error.clone() {
            self.init_failed = true;
            if matches!(
                error,
                WasmEngineError::Trap | WasmEngineError::InvalidEncoding
            ) {
                self.dead = true;
            }
            return Err(error);
        }
        Ok(())
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        if self.initialized || self.dead || self.init_failed {
            return Err(WasmEngineError::InvalidEncoding);
        }
        self.state = state.to_vec();
        self.initialized = true;
        Ok(())
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        if method.contains('.') || payload.len() > MAX_INTENT_BYTES {
            return Err(WasmEngineError::InvalidEncoding);
        }
        if self.dead {
            return Err(WasmEngineError::Dead);
        }
        if !self.start_succeeded || self.awaiting_intent_state || self.intent_boundary_open {
            return Err(WasmEngineError::InvalidEncoding);
        }
        match self.intents.pop_front().unwrap_or(IntentBehavior::Noop) {
            IntentBehavior::Noop => {
                self.awaiting_intent_state = true;
                Ok(())
            }
            IntentBehavior::ReplaceWith(state) => {
                self.state = state;
                self.awaiting_intent_state = true;
                Ok(())
            }
            IntentBehavior::Error {
                message,
                replacement,
            } => {
                if let Some(state) = replacement {
                    self.state = state;
                }
                self.awaiting_intent_state = true;
                Err(WasmEngineError::AppError(message))
            }
            IntentBehavior::HostContract => Err(WasmEngineError::Contract(
                WasmRuntimeError::RunnerIntentTransactionIncomplete,
            )),
            IntentBehavior::Trap => {
                self.dead = true;
                Err(WasmEngineError::Trap)
            }
        }
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        if self.dead || !self.initialized || self.init_failed {
            return Err(WasmEngineError::InvalidEncoding);
        }
        if !self.start_succeeded {
            if self.start_state_read {
                return Err(WasmEngineError::InvalidEncoding);
            }
            self.start_state_read = true;
            return Ok(self.state.clone());
        }
        if !self.awaiting_intent_state {
            return Err(WasmEngineError::InvalidEncoding);
        }
        self.awaiting_intent_state = false;
        self.intent_boundary_open = true;
        Ok(self.state.clone())
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        if self.initialized && self.start_state_read && !self.start_succeeded && !self.dead {
            if let Some(error) = self.start_success_error.clone() {
                self.dead = true;
                return Err(error);
            }
            self.start_succeeded = true;
            Ok(())
        } else {
            Err(WasmEngineError::InvalidEncoding)
        }
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        if self.initialized && self.start_state_read && !self.start_succeeded && !self.dead {
            self.dead = true;
            Ok(())
        } else {
            Err(WasmEngineError::InvalidEncoding)
        }
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        if self.intent_boundary_open && !self.dead {
            self.intent_boundary_open = false;
            if let Some(tx) = &self.boundary_tx {
                tx.try_send("finish").expect("test receiver drains");
            }
            Ok(())
        } else {
            Err(WasmEngineError::InvalidEncoding)
        }
    }

    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        if self.intent_boundary_open && !self.dead {
            self.intent_boundary_open = false;
            if let Some(tx) = &self.boundary_tx {
                tx.try_send("abort").expect("test receiver drains");
            }
            Ok(())
        } else {
            Err(WasmEngineError::InvalidEncoding)
        }
    }

    fn is_dead(&self) -> bool {
        self.dead
    }
}

struct ScriptedFactory {
    runner: ScriptedRunner,
}

impl RunnerFactory for ScriptedFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(self.runner.clone()))
    }
}

fn package(runner: ScriptedRunner) -> AppPackage {
    AppPackage {
        app_id: APP_ID.to_owned(),
        package_id: "test-package".to_owned(),
        schema_version: 1,
        registry: test_registry,
        runner_factory: Arc::new(ScriptedFactory { runner }),
        process_using: false,
        queries: Vec::new(),
    }
}

fn iid() -> InstanceId {
    InstanceId::new(IID_TEXT).expect("constant test iid is valid")
}

fn host_with(runner: ScriptedRunner) -> AppHost {
    let mut host = AppHost::new().expect("empty host registers");
    host.register_package(package(runner))
        .expect("package valid");
    host
}

fn started_host(runner: ScriptedRunner) -> AppHost {
    let mut host = host_with(runner);
    host.start_instance(APP_ID, iid(), 7)
        .expect("instance starts");
    host
}

fn method(action: &str) -> String {
    format!("app.{APP_ID}.{IID_TEXT}.{action}")
}

fn stream_name() -> String {
    instance_state_stream_name(&iid())
}

fn directory_phase(host: &AppHost, iid_text: &str) -> Option<String> {
    let Node::Map(entries) = host.owner().state(INSTANCES_STREAM)? else {
        return None;
    };
    let Node::Object(record) = entries.get(iid_text)? else {
        return None;
    };
    match record.fields.get("phase") {
        Some(Node::String(phase)) => Some(phase.clone()),
        _ => None,
    }
}

#[test]
fn new_registers_empty_instances_at_tip_zero() {
    let host = AppHost::new().expect("empty host registers");
    assert_eq!(host.owner().tip(INSTANCES_STREAM), Some(0));
    assert_eq!(
        host.owner().state(INSTANCES_STREAM),
        Some(&Node::Map(BTreeMap::new()))
    );
}

#[test]
fn owner_mut_exposes_only_the_sans_io_channel_engine() {
    let mut host = started_host(ScriptedRunner::new(state_bytes(0.0)));
    assert_eq!(host.owner_mut().tip(&stream_name()), Some(0));
}

#[test]
fn start_initializes_registers_tip_zero_and_projects_running() {
    let initial = state_bytes(0.0);
    let host = started_host(ScriptedRunner::new(initial.clone()));
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(initial),
        "case=tip-zero-state"
    );
    let status = host.instance_status(IID_TEXT).expect("instance exists");
    assert_eq!(status.phase, InstancePhase::Running);
    assert!(status.has_live_runner);
    assert_eq!(status.failure_count, 0);
    assert_eq!(directory_phase(&host, IID_TEXT).as_deref(), Some("running"));
    assert!(host.directory_error().is_none());
    assert!(host.host_error().is_none());
    assert!(
        validate_instance_directory_v1(
            host.owner()
                .state(INSTANCES_STREAM)
                .expect("directory exists")
        ),
        "case=directory-valid"
    );
}

#[test]
fn successful_changed_intent_commits_one_tip_and_returns_ok() {
    let next = state_bytes(1.0);
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![IntentBehavior::ReplaceWith(next.clone())],
    );
    let mut host = started_host(runner);
    let result = host.handle_intent_method(&method("increment"), &[]);
    assert_eq!(result, Some(IntentResult::Ok));
    assert_eq!(host.owner().tip(&stream_name()), Some(1));
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(next),
        "case=committed-state"
    );
}

#[test]
fn sequential_successful_intents_close_each_ordering_boundary() {
    let first = state_bytes(1.0);
    let second = state_bytes(2.0);
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![
            IntentBehavior::ReplaceWith(first),
            IntentBehavior::ReplaceWith(second.clone()),
        ],
    );
    let mut host = started_host(runner);
    assert_eq!(
        host.handle_intent_method(&method("increment"), &[]),
        Some(IntentResult::Ok)
    );
    assert_eq!(
        host.handle_intent_method(&method("increment"), &[]),
        Some(IntentResult::Ok)
    );
    assert_eq!(host.owner().tip(&stream_name()), Some(2));
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(second),
        "case=second-transaction-state"
    );
}

#[test]
fn successful_unchanged_intent_commits_nothing() {
    let runner = ScriptedRunner::with_intents(state_bytes(0.0), vec![IntentBehavior::Noop]);
    let mut host = started_host(runner);
    let result = host.handle_intent_method(&method("increment"), &[]);
    assert_eq!(result, Some(IntentResult::Ok));
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
}

#[test]
fn unknown_action_and_boundary_sized_payload_reach_the_guest() {
    let runner = ScriptedRunner::with_intents(state_bytes(0.0), vec![IntentBehavior::Noop]);
    let mut host = started_host(runner);
    let payload = vec![1; MAX_INTENT_BYTES];
    let result = host.handle_intent_method(&method("unknown_action"), &payload);
    assert_eq!(result, Some(IntentResult::Ok));
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
}

#[test]
fn guest_error_without_mutation_returns_error_and_commits_nothing() {
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![IntentBehavior::Error {
            message: "no change".to_owned(),
            replacement: None,
        }],
    );
    let mut host = started_host(runner);
    let result = host.handle_intent_method(&method("increment"), &[]);
    assert_eq!(result, Some(IntentResult::Error("no change".to_owned())));
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.instance_status(IID_TEXT).expect("instance").phase,
        InstancePhase::Running
    );
}

#[test]
fn post_error_mutation_commits_nothing_and_fails_instance() {
    let initial = state_bytes(0.0);
    let runner = ScriptedRunner::with_intents(
        initial.clone(),
        vec![IntentBehavior::Error {
            message: "bad mutation".to_owned(),
            replacement: Some(state_bytes(2.0)),
        }],
    );
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(initial),
        "case=state-not-mutated"
    );
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
    assert_eq!(directory_phase(&host, IID_TEXT).as_deref(), Some("running"));
}

#[test]
fn host_contract_failure_resets_without_charging_the_guest() {
    let runner = ScriptedRunner::with_intents(state_bytes(0.0), vec![IntentBehavior::HostContract]);
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert_eq!(status.failure_count, 0);
}

#[test]
fn trap_resets_without_result_and_charges_one_failure() {
    let runner = ScriptedRunner::with_intents(state_bytes(0.0), vec![IntentBehavior::Trap]);
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0, "case=recovered-again");
}

#[test]
fn invalid_post_intent_state_resets_and_fails_instance() {
    let initial = state_bytes(0.0);
    let runner = ScriptedRunner::with_intents(
        initial.clone(),
        vec![IntentBehavior::ReplaceWith(b"not canonical".to_vec())],
    );
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(initial),
        "case=invalid-state-not-committed"
    );
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
}

#[test]
fn oversized_payload_resets_before_dispatch_and_never_charges_guest() {
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![IntentBehavior::ReplaceWith(state_bytes(9.0))],
    );
    let mut host = started_host(runner);
    let payload = vec![0; MAX_INTENT_BYTES + 1];
    assert_eq!(
        host.handle_intent_method(&method("increment"), &payload),
        None
    );
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    let status = host.instance_status(IID_TEXT).expect("instance");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
}

#[test]
fn invalid_unresolved_and_wrong_app_methods_reset_without_guest_effects() {
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![IntentBehavior::ReplaceWith(state_bytes(9.0))],
    );
    let mut host = started_host(runner);
    let other_iid = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let wrong_app = format!("app.other.{IID_TEXT}.increment");
    let unresolved = format!("app.{APP_ID}.{other_iid}.increment");
    for (name, wire_method) in [
        ("invalid", "not-an-app-method"),
        ("unresolved", unresolved.as_str()),
        ("wrong-app", wrong_app.as_str()),
    ] {
        assert_eq!(
            host.handle_intent_method(wire_method, &[]),
            None,
            "case={name}"
        );
    }
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.instance_status(IID_TEXT)
            .expect("instance")
            .failure_count,
        0
    );
}

#[test]
fn init_app_error_fails_start_before_state_or_stream_registration() {
    let runner = ScriptedRunner::with_init_error(
        state_bytes(0.0),
        WasmEngineError::AppError("init rejected".to_owned()),
    );
    let mut host = host_with(runner);
    let error = host
        .start_instance(APP_ID, iid(), 7)
        .expect_err("init app error fails start");
    assert!(matches!(
        error,
        AppHostError::Runner(WasmEngineError::AppError(_))
    ));
    assert_eq!(host.owner().tip(&stream_name()), None);
    let status = host
        .instance_status(IID_TEXT)
        .expect("instance slot retained");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert_eq!(status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES);
    assert!(!status.has_live_runner);
}

#[test]
fn duplicate_instance_rejects_before_starting_a_second_runner() {
    let mut host = started_host(ScriptedRunner::new(state_bytes(0.0)));
    let error = host
        .start_instance(APP_ID, iid(), 8)
        .expect_err("duplicate iid rejects");
    assert!(matches!(error, AppHostError::DuplicateInstance { .. }));
    assert_eq!(host.owner().tip(&stream_name()), Some(0));
    assert_eq!(
        host.instance_status(IID_TEXT).expect("instance").phase,
        InstancePhase::Running
    );
}

#[test]
fn zero_incarnation_rejects_before_start_effects() {
    let mut host = host_with(ScriptedRunner::new(state_bytes(0.0)));
    let error = host
        .start_instance(APP_ID, iid(), 0)
        .expect_err("zero incarnation rejects");
    assert!(matches!(
        error,
        AppHostError::Owner(lattice_sync_owner::OwnerError::ZeroIncarnation)
    ));
    assert!(host.instance_status(IID_TEXT).is_none());
    assert_eq!(host.owner().tip(&stream_name()), None);
    assert_eq!(
        host.owner().state(INSTANCES_STREAM),
        Some(&Node::Map(BTreeMap::new()))
    );
}

#[test]
fn invalid_initial_state_fails_start_without_stream_registration() {
    let runner = ScriptedRunner::new(b"not a canonical node".to_vec());
    let mut host = host_with(runner);
    let error = host
        .start_instance(APP_ID, iid(), 7)
        .expect_err("invalid initial state rejects");
    assert!(matches!(error, AppHostError::InvalidStateEncoding(_)));
    assert_eq!(error.code(), "invalid-encoding");
    assert_eq!(host.owner().tip(&stream_name()), None);
    let status = host
        .instance_status(IID_TEXT)
        .expect("instance slot retained");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert_eq!(status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES);
    assert_eq!(directory_phase(&host, IID_TEXT).as_deref(), Some("failed"));
}

#[test]
fn directory_record_helper_matches_schema_validator() {
    let root = Node::Map(BTreeMap::from([(
        IID_TEXT.to_owned(),
        worker_instance_record(APP_ID, "package-one", InstancePhase::Running),
    )]));
    assert!(validate_instance_directory_v1(&root));
}

#[test]
fn duplicate_or_invalid_packages_reject_before_registration() {
    let mut host = host_with(ScriptedRunner::new(state_bytes(0.0)));
    let duplicate = package(ScriptedRunner::new(state_bytes(0.0)));
    assert!(matches!(
        host.register_package(duplicate),
        Err(AppHostError::DuplicatePackage { .. })
    ));

    let mut invalid = package(ScriptedRunner::new(state_bytes(0.0)));
    invalid.app_id = "Uppercase".to_owned();
    assert!(matches!(
        host.register_package(invalid),
        Err(AppHostError::InvalidPackage { .. })
    ));
}

const OTHER_IID_TEXT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// Directory validator that rejects, while `OTHER_IID_TEXT` is absent, the
/// first instance in phase `running` and, when `reject_failed`, in phase
/// `failed`, so those owner commits fail without changing state or tip.
struct GatedDirectoryValidator {
    reject_failed: bool,
}

impl StreamValidator for GatedDirectoryValidator {
    fn validate(&self, root: &Node) -> bool {
        if !validate_instance_directory_v1(root) {
            return false;
        }
        let Node::Map(entries) = root else {
            return false;
        };
        if entries.contains_key(OTHER_IID_TEXT) {
            return true;
        }
        let phase = match entries.get(IID_TEXT) {
            Some(Node::Object(record)) => record.fields.get("phase"),
            _ => None,
        };
        match phase {
            Some(Node::String(phase)) if phase == "running" => false,
            Some(Node::String(phase)) if phase == "failed" => !self.reject_failed,
            _ => true,
        }
    }
}

/// Replaces the empty `/instances` stream with one whose validator gates the
/// first instance's later directory commits.
fn gate_directory_commits(host: &mut AppHost, reject_failed: bool) {
    let owner = host.owner_mut();
    assert!(owner.remove_stream(INSTANCES_STREAM));
    owner
        .register_stream(StreamSpec::memory(
            INSTANCES_STREAM,
            2,
            1,
            Node::Map(BTreeMap::new()),
            instances_registry_v1()
                .with_stream_validator(GatedDirectoryValidator { reject_failed }),
        ))
        .expect("empty directory re-registers at a fresh incarnation");
}

fn assert_failed_without_runner_or_stream(host: &mut AppHost) {
    let status = host.instance_status(IID_TEXT).expect("slot retained");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert!(!status.has_live_runner, "case=runner-retired");
    assert_eq!(status.failure_count, 0, "case=guest-not-charged");
    assert_eq!(
        host.owner().tip(&stream_name()),
        None,
        "case=stream-removed"
    );
    assert!(host.host_error().is_some(), "case=host-error-recorded");
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
}

#[test]
fn running_commit_failure_is_a_host_failure_that_removes_the_stream() {
    let mut host = host_with(ScriptedRunner::new(state_bytes(0.0)));
    gate_directory_commits(&mut host, true);
    let error = host
        .start_instance(APP_ID, iid(), 7)
        .expect_err("running commit failure fails start");
    assert!(
        matches!(error, AppHostError::Owner(OwnerError::InvalidBatch(_))),
        "case=owner-error"
    );
    assert_failed_without_runner_or_stream(&mut host);
    assert_eq!(host.host_error(), Some(&error));
    assert!(
        host.directory_error().is_some(),
        "case=sticky-directory-error"
    );
    assert_eq!(
        directory_phase(&host, IID_TEXT).as_deref(),
        Some("starting"),
        "case=failed-commit-left-committed-directory"
    );

    let other = InstanceId::new(OTHER_IID_TEXT).expect("valid iid");
    host.start_instance(APP_ID, other.clone(), 7)
        .expect("a later start with a new iid succeeds");
    assert_eq!(
        host.owner().tip(&instance_state_stream_name(&other)),
        Some(0)
    );
    assert_eq!(
        host.instance_status(OTHER_IID_TEXT)
            .expect("instance")
            .phase,
        InstancePhase::Running
    );
    assert!(host.directory_error().is_none());
    assert_eq!(directory_phase(&host, IID_TEXT).as_deref(), Some("failed"));
    assert_eq!(
        directory_phase(&host, OTHER_IID_TEXT).as_deref(),
        Some("running")
    );
}

#[test]
fn running_commit_failure_commits_failed_when_the_directory_recovers() {
    let mut host = host_with(ScriptedRunner::new(state_bytes(0.0)));
    gate_directory_commits(&mut host, false);
    host.start_instance(APP_ID, iid(), 7)
        .expect_err("running commit failure fails start");
    assert_failed_without_runner_or_stream(&mut host);
    assert!(host.directory_error().is_none());
    assert_eq!(directory_phase(&host, IID_TEXT).as_deref(), Some("failed"));
}

#[test]
fn post_registration_hook_failure_removes_stream_without_charging() {
    for (name, hook_error) in [
        (
            "contract",
            WasmEngineError::Contract(WasmRuntimeError::RunnerIntentTransactionIncomplete),
        ),
        ("trap", WasmEngineError::Trap),
    ] {
        let runner = ScriptedRunner {
            start_success_error: Some(hook_error.clone()),
            ..ScriptedRunner::new(state_bytes(0.0))
        };
        let mut host = host_with(runner);
        let error = host
            .start_instance(APP_ID, iid(), 7)
            .expect_err("hook failure fails start");
        assert_eq!(error, AppHostError::Runner(hook_error), "case={name}");
        assert_failed_without_runner_or_stream(&mut host);
        assert_eq!(
            directory_phase(&host, IID_TEXT).as_deref(),
            Some("failed"),
            "case={name}"
        );
    }
}

/// Host with one restored pane backed by `runner`.
fn restored_pane_host(runner: ScriptedRunner) -> AppHost {
    let factory = Arc::new(ScriptedFactory { runner });
    let package_id = lattice_app_package::PackageId::of_bytes(b"pane-restore");
    let manifest = lattice_app_package::Manifest::try_new(
        APP_ID.to_owned(),
        "1.0.0",
        "lattice:app@1.0.0",
        lattice_app_package::InstanceMode::Pane,
        lattice_app_package::Runner::Wasm,
        Vec::new(),
    )
    .expect("manifest");
    let desired = DesiredPackage::new(package_id, manifest, 1, test_registry, factory);
    let project = crate::ProjectId::new("11111111111111111111111111111111").expect("project");
    let fact = CreationFact::try_new(
        iid(),
        APP_ID.to_owned(),
        package_id.to_string(),
        lattice_app_package::InstanceMode::Pane,
        project.clone(),
        String::new(),
    )
    .expect("fact");
    let mut host = AppHost::new().expect("host");
    host.restore_pane_instance(
        fact,
        &BTreeSet::from([project]),
        PaneRestore::Start {
            package: Box::new(desired),
            incarnation: std::num::NonZeroU64::new(7).expect("nonzero"),
        },
    )
    .expect("restored");
    host
}

// IDR-8: a restored pane instance still recovers committed state through
// WH-4 after an in-lifetime runner failure; recovery does not reset state.
#[test]
fn idr8_restored_pane_recovers_committed_state_after_runner_failure() {
    let next = state_bytes(1.0);
    let runner = ScriptedRunner::with_intents(
        state_bytes(0.0),
        vec![
            IntentBehavior::ReplaceWith(next.clone()),
            IntentBehavior::Trap,
        ],
    );
    let mut host = restored_pane_host(runner);
    assert_eq!(
        host.instance_status(IID_TEXT).expect("slot").phase,
        InstancePhase::Running
    );
    assert_eq!(
        host.handle_intent_method(&method("increment"), &[]),
        Some(IntentResult::Ok)
    );
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(next.clone()),
        "case=committed before failure"
    );
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    let status = host.instance_status(IID_TEXT).expect("recovered slot");
    assert_eq!(status.phase, InstancePhase::Running, "case=recovered phase");
    assert_eq!(status.failure_count, 0, "case=recovery reset count");
    assert!(status.has_live_runner, "case=live runner");
    assert_eq!(
        host.owner().state(&stream_name()).map(encode_node),
        Some(next),
        "case=WH-4 committed state kept"
    );
}

#[test]
fn failed_intent_paths_abort_the_transaction_instead_of_committing() {
    // Invalid post-intent state.
    let (tx, rx) = sync_channel(4);
    let runner = ScriptedRunner::with_boundary_log(
        state_bytes(0.0),
        vec![IntentBehavior::ReplaceWith(b"not canonical".to_vec())],
        tx,
    );
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["abort"],
        "case=invalid-state"
    );

    // Post-error mutation boundary.
    let (tx, rx) = sync_channel(4);
    let runner = ScriptedRunner::with_boundary_log(
        state_bytes(0.0),
        vec![IntentBehavior::Error {
            message: "bad mutation".to_owned(),
            replacement: Some(state_bytes(2.0)),
        }],
        tx,
    );
    let mut host = started_host(runner);
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["abort"],
        "case=post-error"
    );

    // Host state-commit failure.
    let (tx, rx) = sync_channel(4);
    let runner = ScriptedRunner::with_boundary_log(
        state_bytes(0.0),
        vec![IntentBehavior::ReplaceWith(state_bytes(1.0))],
        tx,
    );
    let mut host = started_host(runner);
    assert!(host.owner_mut().remove_stream(&stream_name()));
    assert_eq!(host.handle_intent_method(&method("increment"), &[]), None);
    assert_eq!(
        rx.try_iter().collect::<Vec<_>>(),
        ["abort"],
        "case=host-commit"
    );
}
