//! Host transaction policy tests for 1.1.0 query, process-event, state-delta,
//! and process journal recovery (WH-25, WH-35, WH-51, WH-52, WH-55, WH-58,
//! IDR-28).
#![expect(
    clippy::expect_used,
    reason = "deterministic test harness failures are test failures"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use lattice_app_host::{
    AppHost, AppPackage, InstancePhase, ProcessEntry, ProcessRecord, ProcessRecovery,
    ProcessRecoverySource, ReconnectInstances, ReconnectOutcome, RunnerContext, RunnerDriver,
    RunnerFactory,
};
use lattice_sync_state::{Node, Registry, encode_node};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{
    IntentResult, ProcOutput, ProcRef, ProcessError, ProcessEvent, WasmRuntimeError,
};
use lattice_workspace::{INSTANCES_STREAM, InstanceId};

const APP_ID: &str = "dev.test.pane";
const IID: &str = "00000000000000000000000000000051";

fn state(count: f64) -> Vec<u8> {
    encode_node(&Node::Number(
        lattice_sync_state::Number::try_new(count).expect("number"),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Query {
    Ok,
    Mutate,
    AppError,
    StateTrap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Process {
    Ok,
    AppError,
    AppErrorMutate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delta {
    Root,
    Trap,
    Contract,
}

#[derive(Clone, Debug)]
struct Config {
    query: Query,
    process: Process,
    delta: Delta,
    process_using: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Context {
        iid: String,
        processes: usize,
        entries: usize,
    },
    Replayed,
    ReplayCommitted,
}

struct FixedSource(ProcessRecovery);

impl ProcessRecoverySource for FixedSource {
    fn fresh_recovery(&mut self, _iid: &str) -> Option<ProcessRecovery> {
        Some(self.0.clone())
    }
}

struct Factory {
    config: Config,
    tx: SyncSender<Event>,
    fail_empty_processes_recovery: bool,
}

impl RunnerFactory for Factory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(FakeRunner {
            config: self.config.clone(),
            tx: self.tx.clone(),
            state: state(1.0),
            state_trap: false,
            dead: false,
        }))
    }

    fn instantiate_runner_with(
        &self,
        context: &RunnerContext<'_>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        if self.fail_empty_processes_recovery
            && let Some(recovery) = context.recovery
            && recovery.processes().is_empty()
        {
            return Err(WasmEngineError::Process(ProcessError::SpawnFailed));
        }
        if let Some(recovery) = context.recovery {
            let _sent = self.tx.try_send(Event::Context {
                iid: context.iid.as_str().to_owned(),
                processes: recovery.processes().len(),
                entries: recovery.entries().len(),
            });
        }
        self.instantiate_runner()
    }
}

struct FakeRunner {
    config: Config,
    tx: SyncSender<Event>,
    state: Vec<u8>,
    state_trap: bool,
    dead: bool,
}

impl RunnerDriver for FakeRunner {
    fn init(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.state = state.to_vec();
        Ok(())
    }

    fn init_replay(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn intent(&mut self, method: &str, _payload: &[u8]) -> Result<(), WasmEngineError> {
        match method {
            "trap" => {
                self.dead = true;
                Err(WasmEngineError::Trap)
            }
            "change" => {
                self.state = state(2.0);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn process_event(&mut self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        let _sent = self.tx.try_send(Event::Replayed);
        if self.config.process == Process::Ok {
            if let ProcessEvent::Output(output) = event
                && output.bytes() == b"grow"
            {
                self.state = state(2.0);
            }
            return Ok(());
        }
        if self.config.process == Process::AppErrorMutate {
            self.state = state(2.0);
        }
        Err(WasmEngineError::AppError("guest error".to_owned()))
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        if self.state_trap {
            self.dead = true;
            return Err(WasmEngineError::Trap);
        }
        Ok(self.state.clone())
    }

    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        match self.config.delta {
            Delta::Root => Ok(Vec::new()),
            Delta::Trap => {
                self.dead = true;
                Err(WasmEngineError::Trap)
            }
            Delta::Contract => Err(WasmEngineError::Contract(
                WasmRuntimeError::RunnerIntentTransactionIncomplete,
            )),
        }
    }

    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        match self.config.query {
            Query::Ok => Ok(b"reply".to_vec()),
            Query::Mutate => {
                self.state = state(2.0);
                Ok(b"reply".to_vec())
            }
            Query::AppError => Err(WasmEngineError::AppError("query error".to_owned())),
            Query::StateTrap => {
                self.state_trap = true;
                Ok(b"reply".to_vec())
            }
        }
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        let _sent = self.tx.try_send(Event::ReplayCommitted);
        Ok(())
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }

    fn is_dead(&self) -> bool {
        self.dead
    }
}

fn host_with(config: Config, recovery: Option<ProcessRecovery>) -> (AppHost, Receiver<Event>) {
    let (tx, rx) = sync_channel(16);
    let package = AppPackage {
        app_id: APP_ID.to_owned(),
        package_id: "test-package".to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(Factory {
            config: config.clone(),
            tx,
            fail_empty_processes_recovery: false,
        }),
        process_using: config.process_using,
        queries: vec!["q".to_owned()],
    };
    let mut host = AppHost::new().expect("host");
    host.register_package(package).expect("package");
    if let Some(recovery) = recovery {
        host.set_process_recovery_source(Box::new(FixedSource(recovery)));
    }
    let iid = InstanceId::new(IID).expect("iid");
    host.start_instance(APP_ID, iid, 1).expect("start");
    (host, rx)
}

fn method(action: &str) -> String {
    format!("app.{APP_ID}.{IID}.{action}")
}

fn config() -> Config {
    Config {
        query: Query::Ok,
        process: Process::Ok,
        delta: Delta::Root,
        process_using: false,
    }
}

#[test]
fn query_app_error_unchanged_keeps_runner_live_and_uncharged() {
    let (mut host, _rx) = host_with(
        Config {
            query: Query::AppError,
            ..config()
        },
        None,
    );
    assert_eq!(host.handle_app_call(&method("q"), &[]), None);
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
    assert_eq!(host.handle_app_call(&method("q"), &[]), None);
    assert_eq!(host.instance_status(IID).expect("status").failure_count, 0);
}

#[test]
fn query_state_mutation_fails_as_invalid_encoding_and_recovers() {
    let (mut host, _rx) = host_with(
        Config {
            query: Query::Mutate,
            ..config()
        },
        None,
    );
    assert_eq!(host.handle_app_call(&method("q"), &[]), None);
    assert_eq!(
        host.host_error().map(|e| e.code()),
        Some("invalid-encoding")
    );
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert!(status.has_live_runner);
    let stream = lattice_workspace::instance_state_stream_name(&InstanceId::new(IID).expect("iid"));
    assert_eq!(
        host.owner().state(&stream).cloned(),
        Some(Node::Number(
            lattice_sync_state::Number::try_new(1.0).expect("number")
        ))
    );
}

#[test]
fn query_state_trap_uses_failure_class_and_recovers() {
    let (mut host, _rx) = host_with(
        Config {
            query: Query::StateTrap,
            ..config()
        },
        None,
    );
    assert_eq!(host.handle_app_call(&method("q"), &[]), None);
    assert_eq!(host.host_error().map(|e| e.code()), Some("trap"));
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert!(status.has_live_runner);
    assert_eq!(status.failure_count, 0);
}

#[test]
fn process_event_app_error_unchanged_rejects_without_charge() {
    let (mut host, _rx) = host_with(
        Config {
            process: Process::AppError,
            ..config()
        },
        None,
    );
    let outcome = host.handle_process_event(IID, &ProcessEvent::Gap);
    assert_eq!(outcome, lattice_app_host::ProcessEventOutcome::Rejected);
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
    assert_eq!(host.host_error(), None);
}

#[test]
fn process_event_app_error_with_mutation_fails_as_invalid_encoding() {
    let (mut host, _rx) = host_with(
        Config {
            process: Process::AppErrorMutate,
            ..config()
        },
        None,
    );
    let outcome = host.handle_process_event(IID, &ProcessEvent::Gap);
    assert_eq!(outcome, lattice_app_host::ProcessEventOutcome::Failed);
    assert_eq!(
        host.host_error().map(|e| e.code()),
        Some("invalid-encoding")
    );
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
}

#[test]
fn intent_state_delta_trap_fails_over_and_recovers() {
    let (mut host, _rx) = host_with(
        Config {
            delta: Delta::Trap,
            ..config()
        },
        None,
    );
    assert_eq!(host.handle_intent_method(&method("change"), &[]), None);
    assert_eq!(host.host_error().map(|e| e.code()), Some("trap"));
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.failure_count, 0);
    assert!(status.has_live_runner);
}

#[test]
fn intent_state_delta_contract_failure_marks_failed() {
    let (mut host, _rx) = host_with(
        Config {
            delta: Delta::Contract,
            ..config()
        },
        None,
    );
    assert_eq!(host.handle_intent_method(&method("change"), &[]), None);
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert!(!status.has_live_runner);
}

#[test]
fn process_runner_trap_recovers_from_fresh_journal_replay_keeping_stream() {
    let recovery = ProcessRecovery::try_new(
        0,
        0,
        0,
        1,
        vec![ProcessRecord::try_new(1, 1, "shell".to_owned(), 42, 80, 24, None).expect("record")],
        vec![
            ProcessEntry::try_new(
                0,
                ProcessEvent::Output(
                    ProcOutput::try_new(ProcRef::try_new(1, 1).expect("ref"), b"hi".to_vec())
                        .expect("output"),
                ),
            )
            .expect("entry"),
        ],
        false,
    )
    .expect("recovery");
    let (mut host, rx) = host_with(
        Config {
            process_using: true,
            ..config()
        },
        Some(recovery),
    );
    let iid = InstanceId::new(IID).expect("iid");
    let before = host.instance_status(IID).expect("status").incarnation;
    assert_eq!(host.handle_intent_method(&method("trap"), &[]), None);
    let status = host.instance_status(IID).expect("status");
    assert_eq!(status.phase, InstancePhase::Running);
    assert_eq!(status.incarnation, before);
    assert!(status.has_live_runner);
    assert_eq!(status.failure_count, 0);
    assert_eq!(
        host.handle_intent_method(&method("ok"), &[]),
        Some(IntentResult::Ok)
    );
    let events: Vec<Event> = rx.try_iter().collect();
    assert!(
        events.contains(&Event::Context {
            iid: IID.to_owned(),
            processes: 1,
            entries: 1,
        }),
        "case=context events={events:?}"
    );
    assert!(
        events.contains(&Event::ReplayCommitted),
        "case=committed events={events:?}"
    );
    assert!(
        events.contains(&Event::Replayed),
        "case=replayed events={events:?}"
    );
    let stream = lattice_workspace::instance_state_stream_name(&iid);
    assert!(host.owner().state(&stream).is_some());
}

fn grow_recovery() -> ProcessRecovery {
    ProcessRecovery::try_new(
        8,
        16,
        1,
        2,
        vec![ProcessRecord::try_new(1, 1, "shell".to_owned(), 42, 80, 24, None).expect("record")],
        vec![
            ProcessEntry::try_new(
                1,
                ProcessEvent::Output(
                    ProcOutput::try_new(ProcRef::try_new(1, 1).expect("ref"), b"grow".to_vec())
                        .expect("output"),
                ),
            )
            .expect("entry"),
        ],
        true,
    )
    .expect("recovery")
}

#[test]
fn reconnect_process_instances_rebuilds_surviving_journal() {
    let (mut host, _rx) = host_with(
        Config {
            process_using: true,
            ..config()
        },
        None,
    );
    let iid = InstanceId::new(IID).expect("iid");
    let stream = lattice_workspace::instance_state_stream_name(&iid);
    let incarnation_before = host.instance_status(IID).expect("status").incarnation;

    host.suspend_process_runners();
    let suspended = host.instance_status(IID).expect("suspended status");
    assert_eq!(suspended.phase, InstancePhase::Running);
    assert!(!suspended.has_live_runner);
    assert_eq!(host.handle_intent_method(&method("ok"), &[]), None);

    let outcome =
        host.reconnect_process_instances(&BTreeMap::from([(IID.to_owned(), grow_recovery())]));
    assert_eq!(
        outcome,
        ReconnectInstances::Completed(ReconnectOutcome {
            rebuilt: 1,
            failed: 0,
        }),
        "case=rebuilt-degraded"
    );
    let rebuilt = host.instance_status(IID).expect("rebuilt status");
    assert_eq!(rebuilt.phase, InstancePhase::Degraded);
    assert_eq!(rebuilt.incarnation, incarnation_before, "case=PR-38");
    assert!(rebuilt.has_live_runner);
    assert_eq!(
        host.owner().state(&stream),
        Some(&Node::Number(
            lattice_sync_state::Number::try_new(2.0).expect("number")
        )),
        "case=updated-committed-state"
    );
}

#[test]
fn reconnect_process_instances_fails_missing_journal() {
    let (mut host, _rx) = host_with(
        Config {
            process_using: true,
            ..config()
        },
        None,
    );
    host.suspend_process_runners();
    let missing = host.reconnect_process_instances(&BTreeMap::new());
    assert_eq!(
        missing,
        ReconnectInstances::Completed(ReconnectOutcome {
            rebuilt: 0,
            failed: 1,
        }),
        "case=missing-journal-fails"
    );
    let failed = host.instance_status(IID).expect("failed status");
    assert_eq!(failed.phase, InstancePhase::Failed);
    assert!(!failed.has_live_runner);
}

#[test]
fn reconnect_process_instances_commits_failed_before_daemon_unavailable() {
    const IID_2: &str = "00000000000000000000000000000052";
    let (tx, _rx) = sync_channel(16);
    let package = AppPackage {
        app_id: APP_ID.to_owned(),
        package_id: "test-package".to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(Factory {
            config: Config {
                process_using: true,
                ..config()
            },
            tx,
            fail_empty_processes_recovery: true,
        }),
        process_using: true,
        queries: vec!["q".to_owned()],
    };
    let mut host = AppHost::new().expect("host");
    host.register_package(package).expect("package");
    host.start_instance(APP_ID, InstanceId::new(IID).expect("iid1"), 1)
        .expect("start 1");
    host.start_instance(APP_ID, InstanceId::new(IID_2).expect("iid2"), 1)
        .expect("start 2");

    let unavailable_recovery =
        ProcessRecovery::try_new(0, 0, 0, 1, Vec::new(), Vec::new(), false).expect("recovery");
    host.suspend_process_runners();
    let res = host
        .reconnect_process_instances(&BTreeMap::from([(IID_2.to_owned(), unavailable_recovery)]));
    assert_eq!(res, ReconnectInstances::DaemonUnavailable);

    let phase = host
        .owner()
        .state(INSTANCES_STREAM)
        .and_then(|node| match node {
            Node::Map(records) => records.get(IID),
            _ => None,
        })
        .and_then(|node| match node {
            Node::Object(record) => record.fields.get("phase"),
            _ => None,
        });
    assert_eq!(
        phase,
        Some(&Node::String("failed".to_owned())),
        "case=failed-committed-before-daemon-unavailable"
    );

    let retry =
        host.reconnect_process_instances(&BTreeMap::from([(IID_2.to_owned(), grow_recovery())]));
    assert_eq!(
        retry,
        ReconnectInstances::Completed(ReconnectOutcome {
            rebuilt: 1,
            failed: 0,
        })
    );
    assert_eq!(
        host.instance_status(IID_2).expect("iid2 status").phase,
        InstancePhase::Degraded
    );
}
