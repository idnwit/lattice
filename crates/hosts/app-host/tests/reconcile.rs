//! `AppHost` reconciliation: scoped singletons start at their ID-36 `iid`,
//! package replacement keeps the `iid` under a new stream incarnation,
//! failed instances stay failed (WR-55), and pane instances close with their
//! last placement (IM-12).
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;

use lattice_app_host::{
    AppHost, AppHostError, AppPackage, CloseError, CloseRefusal, CreateError, CreateRefusal,
    CreationFact, CreationFactSink, DesiredPackage, FactStoreError, HostAction, InstancePhase,
    PaneCloseMode, PaneRestore, ProjectId, RunnerDriver, RunnerFactory, StopReason, pane_iid,
    scoped_iid,
};
use lattice_app_package::{InstanceMode, Manifest, PackageId, Runner, SpawnTemplate};
use lattice_sync_owner::{OwnerError, StreamSpec};
use lattice_sync_state::{Node, Registry, StreamValidator, encode_node};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;
use lattice_workspace::{
    INSTANCES_STREAM, InstanceId, instance_state_stream_name, instances_registry_v1,
};

const WORKER_APP: &str = "dev.test.worker";
const PROJECT_APP: &str = "dev.test.project";
const PANE_APP: &str = "dev.test.pane";
const P1: &str = "11111111111111111111111111111111";

/// A runner whose state is an empty map, or whose `init` always traps.
struct TestRunner {
    traps: bool,
    dead: bool,
}

impl RunnerDriver for TestRunner {
    fn init(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        if self.traps {
            self.dead = true;
            return Err(WasmEngineError::Trap);
        }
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
        self.dead
    }
}

struct TestFactory {
    traps: bool,
}

impl RunnerFactory for TestFactory {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(TestRunner {
            traps: self.traps,
            dead: false,
        }))
    }
}

fn package(app: &str, mode: InstanceMode, version: &str, traps: bool) -> DesiredPackage {
    let points = if mode == InstanceMode::Pane {
        Vec::new()
    } else {
        vec!["statusbar".to_owned()]
    };
    let manifest = Manifest::try_new(
        app.to_owned(),
        version,
        "lattice:app@1.0.0",
        mode,
        Runner::Wasm,
        points,
    )
    .expect("valid manifest");
    let id = PackageId::of_bytes(format!("{app}@{version}").as_bytes());
    DesiredPackage::new(
        id,
        manifest,
        1,
        Registry::new,
        Arc::new(TestFactory { traps }),
    )
}

fn prj(text: &str) -> ProjectId {
    ProjectId::new(text).expect("valid project id")
}

fn projects(ids: &[&str]) -> BTreeSet<ProjectId> {
    ids.iter().map(|id| prj(id)).collect()
}

/// An incarnation source counting up from `first`.
fn counter(first: u64) -> impl FnMut() -> NonZeroU64 {
    let mut next = first;
    move || {
        let value = NonZeroU64::new(next).expect("nonzero");
        next += 1;
        value
    }
}

fn record(host: &AppHost, iid: &InstanceId) -> Option<BTreeMap<String, Node>> {
    let Some(Node::Map(records)) = host.owner().state(INSTANCES_STREAM) else {
        return None;
    };
    match records.get(iid.as_str()) {
        Some(Node::Object(object)) => Some(object.fields.clone()),
        _ => None,
    }
}

fn field(host: &AppHost, iid: &InstanceId, name: &str) -> Option<Node> {
    record(host, iid)?.get(name).cloned()
}

fn worker_iid() -> InstanceId {
    scoped_iid(InstanceMode::Worker, WORKER_APP, None)
}

#[test]
fn im15_reconcile_starts_scoped_singletons_with_their_directory_records() {
    let mut host = AppHost::new().expect("host");
    let worker = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    let project = package(PROJECT_APP, InstanceMode::Project, "1.0.0", false);
    let applied = host.reconcile(&[worker.clone(), project], projects(&[P1]), &mut counter(1));
    assert_eq!(applied.len(), 2);
    assert!(applied.iter().all(|(_, outcome)| outcome.is_ok()));

    let iid = worker_iid();
    assert_eq!(field(&host, &iid, "mode"), Some(Node::string("worker")));
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("running")));
    let package_text = worker.id().to_string();
    assert_eq!(
        field(&host, &iid, "package"),
        Some(Node::string(&package_text))
    );
    assert_eq!(
        field(&host, &iid, "extension_points"),
        Some(Node::List(vec![Node::string("statusbar")]))
    );
    assert_eq!(field(&host, &iid, "project"), None);

    let bound = scoped_iid(InstanceMode::Project, PROJECT_APP, Some(&prj(P1)));
    assert_eq!(field(&host, &bound, "mode"), Some(Node::string("project")));
    assert_eq!(field(&host, &bound, "project"), Some(Node::string(P1)));
    assert!(
        host.owner()
            .state(&instance_state_stream_name(&bound))
            .is_some()
    );
}

#[test]
fn reconcile_twice_with_the_same_inputs_applies_nothing() {
    let mut host = AppHost::new().expect("host");
    let packages = [
        package(WORKER_APP, InstanceMode::Worker, "1.0.0", false),
        package(PROJECT_APP, InstanceMode::Project, "1.0.0", false),
        package(PANE_APP, InstanceMode::Pane, "1.0.0", false),
    ];
    let mut incarnations = counter(1);
    let first = host.reconcile(&packages, projects(&[P1]), &mut incarnations);
    assert_eq!(first.len(), 2, "IM-6: the pane app never auto-starts");
    let tip = host.owner().tip(INSTANCES_STREAM);
    let second = host.reconcile(&packages, projects(&[P1]), &mut incarnations);
    assert!(second.is_empty());
    assert_eq!(host.owner().tip(INSTANCES_STREAM), tip);
}

#[test]
fn pp20_package_replace_keeps_the_iid_under_a_new_incarnation() {
    let mut host = AppHost::new().expect("host");
    let mut incarnations = counter(10);
    let old = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    let new = package(WORKER_APP, InstanceMode::Worker, "1.1.0", false);
    host.reconcile(&[old], projects(&[]), &mut incarnations);
    let iid = worker_iid();
    let before = host.instance_status(iid.as_str()).expect("started");

    let applied = host.reconcile(std::slice::from_ref(&new), projects(&[]), &mut incarnations);
    let replace = HostAction::Replace {
        iid: iid.clone(),
        package: new.id(),
    };
    assert_eq!(applied, vec![(replace, Ok(()))]);
    let after = host.instance_status(iid.as_str()).expect("restarted");
    assert_eq!(after.phase, InstancePhase::Running);
    assert_eq!(after.package_id, new.id().to_string());
    assert_ne!(after.incarnation, before.incarnation, "ID-37");
    let stream = instance_state_stream_name(&iid);
    assert_eq!(host.owner().tip(&stream), Some(0), "fresh stream at tip 0");
}

#[test]
fn sp104_replace_retires_the_old_stream_incarnation() {
    let mut host = AppHost::new().expect("host");
    let old = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    let new = package(WORKER_APP, InstanceMode::Worker, "1.1.0", false);
    host.reconcile(&[old], projects(&[]), &mut counter(7));
    // A source repeating the retired incarnation is refused by the owner.
    let applied = host.reconcile(&[new], projects(&[]), &mut counter(7));
    assert_eq!(applied.len(), 1);
    assert_eq!(
        applied[0].1,
        Err(AppHostError::Owner(OwnerError::IncarnationReuse))
    );
    let status = host.instance_status(worker_iid().as_str()).expect("kept");
    assert_eq!(status.phase, InstancePhase::Failed);
}

#[test]
fn wr55_pp52_a_failed_singleton_restarts_only_on_a_package_change() {
    let mut host = AppHost::new().expect("host");
    let broken = package(WORKER_APP, InstanceMode::Worker, "1.0.0", true);
    let mut incarnations = counter(1);
    host.reconcile(
        std::slice::from_ref(&broken),
        projects(&[]),
        &mut incarnations,
    );
    let iid = worker_iid();
    let status = host.instance_status(iid.as_str()).expect("present");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert_eq!(status.failure_count, MAX_CONSECUTIVE_RUNNER_FAILURES);

    assert!(
        host.reconcile(&[broken], projects(&[]), &mut incarnations)
            .is_empty()
    );
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("failed")));

    // PP-20: a package update restarts it on the new package.
    let fixed = package(WORKER_APP, InstanceMode::Worker, "1.0.1", false);
    host.reconcile(&[fixed], projects(&[]), &mut incarnations);
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("running")));
    let status = host.instance_status(iid.as_str()).expect("restarted");
    assert_eq!(status.failure_count, 0, "PP-52: a fresh failure count");
}

#[test]
fn project_removal_closes_the_project_singleton_and_retires_its_stream() {
    let mut host = AppHost::new().expect("host");
    let packages = [package(PROJECT_APP, InstanceMode::Project, "1.0.0", false)];
    let mut incarnations = counter(1);
    host.reconcile(&packages, projects(&[P1]), &mut incarnations);
    let iid = scoped_iid(InstanceMode::Project, PROJECT_APP, Some(&prj(P1)));
    let applied = host.reconcile(&packages, projects(&[]), &mut incarnations);
    let stop = HostAction::Stop {
        iid: iid.clone(),
        reason: StopReason::ScopeEnded,
    };
    assert_eq!(applied, vec![(stop, Ok(()))]);
    assert_eq!(record(&host, &iid), None, "ID-5");
    assert_eq!(host.owner().state(&instance_state_stream_name(&iid)), None);
}

#[test]
fn im12_pane_instances_close_with_their_last_placement_and_keep_their_package() {
    let mut host = AppHost::new().expect("host");
    let mut incarnations = counter(1);
    let v1 = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    let worker = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    host.reconcile(
        &[v1.clone(), worker.clone()],
        projects(&[P1]),
        &mut incarnations,
    );
    let one = NonZeroU64::new(99).expect("nonzero");
    let iid = host
        .create_pane_instance(PANE_APP, P1, [3; 16], one)
        .expect("created");
    assert_eq!(field(&host, &iid, "mode"), Some(Node::string("pane")));
    assert_eq!(field(&host, &iid, "project"), Some(Node::string(P1)));

    // PP-21: a newer package leaves the running pane instance alone.
    let v2 = package(PANE_APP, InstanceMode::Pane, "2.0.0", false);
    let applied = host.reconcile(&[v2, worker], projects(&[P1]), &mut incarnations);
    assert!(applied.is_empty());
    assert_eq!(
        field(&host, &iid, "package"),
        Some(Node::string(&v1.id().to_string()))
    );

    assert_eq!(host.last_placement_closed(&worker_iid()), Ok(None), "IM-22");
    let closed = host.last_placement_closed(&iid);
    assert_eq!(
        closed,
        Ok(Some(HostAction::Stop {
            iid: iid.clone(),
            reason: StopReason::LastPlacementClosed,
        }))
    );
    assert_eq!(record(&host, &iid), None);
    assert_eq!(host.owner().state(&instance_state_stream_name(&iid)), None);
}

#[test]
fn reconcile_never_touches_an_instance_started_outside_it() {
    let mut host = AppHost::new().expect("host");
    host.register_package(AppPackage {
        app_id: "demo".to_owned(),
        package_id: "demo@1".to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(TestFactory { traps: false }),
        process_using: false,
        queries: Vec::new(),
    })
    .expect("registered");
    let demo = InstanceId::new("de300000000000000000000000000001").expect("valid");
    host.start_instance("demo", demo.clone(), 1)
        .expect("started");
    assert!(
        host.reconcile(&[], projects(&[]), &mut counter(1))
            .is_empty()
    );
    assert_eq!(field(&host, &demo, "phase"), Some(Node::string("running")));
}

/// Rejects every directory root holding a record in phase `starting`.
struct NoStartingRecords;

impl StreamValidator for NoStartingRecords {
    fn validate(&self, root: &Node) -> bool {
        let Node::Map(records) = root else {
            return false;
        };
        !records.values().any(|record| {
            matches!(record, Node::Object(object)
                if object.fields.get("phase") == Some(&Node::string("starting")))
        })
    }
}

/// Re-registers `/instances` with its current state so that every later
/// commit showing a `starting` record fails.
fn re_register_directory(host: &mut AppHost, incarnation: u64, registry: Registry) {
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
        .expect("directory re-registers at a fresh incarnation");
}

fn fail_starting_commits(host: &mut AppHost) {
    re_register_directory(
        host,
        2,
        instances_registry_v1().with_stream_validator(NoStartingRecords),
    );
}

/// Accepts a non-empty directory without closing records; rejects both a
/// `closing` commit and the empty removal commit.
struct RejectClosingAndEmpty;

impl StreamValidator for RejectClosingAndEmpty {
    fn validate(&self, root: &Node) -> bool {
        let Node::Map(records) = root else {
            return false;
        };
        !records.is_empty()
            && !records.values().any(|record| {
                matches!(record, Node::Object(object)
                    if object.fields.get("phase") == Some(&Node::string("closing")))
            })
    }
}

/// Accepts any non-empty directory; rejects the empty removal commit.
struct RejectEmptyDirectory;

impl StreamValidator for RejectEmptyDirectory {
    fn validate(&self, root: &Node) -> bool {
        matches!(root, Node::Map(records) if !records.is_empty())
    }
}

/// Every directory record has a host instance behind it.
fn assert_every_record_has_an_instance(host: &AppHost) {
    let Some(Node::Map(records)) = host.owner().state(INSTANCES_STREAM) else {
        panic!("directory missing");
    };
    for iid in records.keys() {
        assert!(
            host.instance_status(iid).is_some(),
            "record {iid} has no instance"
        );
    }
}

#[test]
fn create_reports_a_failed_starting_commit_and_leaves_no_instance() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    fail_starting_commits(&mut host);
    let created = host.create_pane_instance(PANE_APP, P1, [4; 16], counter(5)());
    assert!(
        matches!(created, Err(CreateError::Host(AppHostError::Owner(_)))),
        "no instance exists, so create must fail: {created:?}"
    );
    assert!(host.actual_instances().is_empty());
    assert_every_record_has_an_instance(&host);
}

#[test]
fn replace_with_a_failed_starting_commit_never_leaves_a_record_without_an_instance() {
    let mut host = AppHost::new().expect("host");
    let mut incarnations = counter(1);
    let old = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    let new = package(WORKER_APP, InstanceMode::Worker, "1.1.0", false);
    host.reconcile(&[old], projects(&[]), &mut incarnations);
    fail_starting_commits(&mut host);
    let applied = host.reconcile(&[new], projects(&[]), &mut incarnations);
    assert_eq!(applied.len(), 1);
    assert!(matches!(applied[0].1, Err(AppHostError::Owner(_))));
    assert_every_record_has_an_instance(&host);
    let status = host.instance_status(worker_iid().as_str()).expect("kept");
    assert_eq!(status.phase, InstancePhase::Failed);
    assert_eq!(
        field(&host, &worker_iid(), "phase"),
        Some(Node::string("failed"))
    );
}

#[test]
fn ir10_ir14_explicit_close_refuses_unknown_and_scoped_instances() {
    let mut host = AppHost::new().expect("host");
    let worker = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    host.reconcile(&[worker], projects(&[P1]), &mut counter(1));
    host.register_package(AppPackage {
        app_id: "demo".to_owned(),
        package_id: "demo@1".to_owned(),
        schema_version: 1,
        registry: Registry::new,
        runner_factory: Arc::new(TestFactory { traps: false }),
        process_using: false,
        queries: Vec::new(),
    })
    .expect("registered");
    let demo = InstanceId::new("de300000000000000000000000000001").expect("valid");
    host.start_instance("demo", demo.clone(), 1)
        .expect("started");
    let scoped = worker_iid();
    let cases = [
        ("bad-encoding", "not-an-iid", CloseRefusal::UnknownInstance),
        ("absent", P1, CloseRefusal::UnknownInstance),
        ("scoped", scoped.as_str(), CloseRefusal::NotPaneMode),
        (
            "unreconciled-worker",
            demo.as_str(),
            CloseRefusal::NotPaneMode,
        ),
    ];
    for (name, iid, want) in cases {
        assert_eq!(
            host.begin_pane_close(iid),
            Err(CloseError::Refused(want)),
            "case={name}"
        );
    }
    assert_eq!(
        field(&host, &worker_iid(), "phase"),
        Some(Node::string("running")),
        "IM-26: a refused close leaves the scoped instance running"
    );
}

#[test]
fn ir16_ir17_ir18_close_commits_closing_then_removes_and_retires() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [5; 16], NonZeroU64::MIN)
        .expect("created");
    let stream = instance_state_stream_name(&iid);

    assert_eq!(host.begin_pane_close(iid.as_str()), Ok(iid.clone()));
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("closing")));
    let tip = host.owner().tip(INSTANCES_STREAM);
    assert_eq!(
        host.begin_pane_close(iid.as_str()),
        Ok(iid.clone()),
        "IR-18"
    );
    assert_eq!(host.owner().tip(INSTANCES_STREAM), tip, "IR-18: no commit");

    host.finish_close(&iid).expect("close removal commits");
    assert_eq!(record(&host, &iid), None, "ID-5");
    assert_eq!(host.owner().state(&stream), None, "SP-104");
    assert_eq!(host.instance_status(iid.as_str()), None);
    assert_eq!(
        host.begin_pane_close(iid.as_str()),
        Err(CloseError::Refused(CloseRefusal::UnknownInstance)),
        "IR-10: a close retried after removal"
    );
}

/// Rejects every directory root holding a record in phase `closing`.
struct NoClosingRecords;

impl StreamValidator for NoClosingRecords {
    fn validate(&self, root: &Node) -> bool {
        let Node::Map(records) = root else {
            return false;
        };
        !records.values().any(|record| {
            matches!(record, Node::Object(object)
                if object.fields.get("phase") == Some(&Node::string("closing")))
        })
    }
}

#[test]
fn ir16_a_failed_closing_commit_refuses_the_close_and_keeps_the_instance() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [6; 16], NonZeroU64::MIN)
        .expect("created");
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
            2,
            1,
            current,
            instances_registry_v1().with_stream_validator(NoClosingRecords),
        ))
        .expect("directory re-registers at a fresh incarnation");

    let got = host.begin_pane_close(iid.as_str());
    assert!(matches!(got, Err(CloseError::Host(_))), "got={got:?}");
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("running")));
    let status = host.instance_status(iid.as_str()).expect("kept");
    assert_eq!(
        status.phase,
        InstancePhase::Running,
        "memory matches the record"
    );
    host.finish_close(&iid).expect("close removal commits");
    assert!(
        record(&host, &iid).is_some(),
        "finish needs a committed close"
    );
}

/// Records every creation-fact write for the single owner thread.
#[expect(
    clippy::disallowed_types,
    reason = "test fake records writes on the single owner thread; no sharing across threads"
)]
struct RecordingSink {
    calls: std::cell::RefCell<Vec<Vec<CreationFact>>>,
    fail: std::cell::RefCell<bool>,
    fail_after: std::cell::RefCell<Option<usize>>,
    succeeded: std::cell::RefCell<usize>,
}

#[expect(
    clippy::disallowed_types,
    reason = "test fake records writes on the single owner thread; no sharing across threads"
)]
impl RecordingSink {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            calls: std::cell::RefCell::new(Vec::new()),
            fail: std::cell::RefCell::new(false),
            fail_after: std::cell::RefCell::new(None),
            succeeded: std::cell::RefCell::new(0),
        })
    }

    fn set_fail(&self, fail: bool) {
        *self.fail.borrow_mut() = fail;
    }

    fn fail_after(&self, writes: usize) {
        *self.fail_after.borrow_mut() = Some(writes);
    }

    fn take_calls(&self) -> Vec<Vec<CreationFact>> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }
}

impl CreationFactSink for RecordingSink {
    fn write_facts(&self, facts: &[CreationFact]) -> Result<(), FactStoreError> {
        let exceeded = self
            .fail_after
            .borrow()
            .is_some_and(|limit| *self.succeeded.borrow() >= limit);
        if *self.fail.borrow() || exceeded {
            return Err(FactStoreError);
        }
        *self.succeeded.borrow_mut() += 1;
        self.calls.borrow_mut().push(facts.to_vec());
        Ok(())
    }
}

struct SharedSink(Rc<RecordingSink>);

impl CreationFactSink for SharedSink {
    fn write_facts(&self, facts: &[CreationFact]) -> Result<(), FactStoreError> {
        self.0.write_facts(facts)
    }
}

// IDR-11, IDR-13: the creation fact is written before the starting delta;
// when that commit fails, the previous store contents are restored.
#[test]
fn idr11_idr13_creation_fact_write_precedes_the_starting_delta_and_rolls_back() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    assert!(sink.take_calls().is_empty(), "case=no scoped fact");
    let first = host
        .create_pane_instance(PANE_APP, P1, [3; 16], counter(2)())
        .expect("first pane");
    assert_eq!(host.actual_instances().len(), 1, "case=first kept");
    sink.take_calls();
    fail_starting_commits(&mut host);
    let created = host.create_pane_instance(PANE_APP, P1, [4; 16], counter(5)());
    assert!(
        matches!(created, Err(CreateError::Host(AppHostError::Owner(_)))),
        "case=failed starting commit: {created:?}"
    );
    assert_eq!(host.actual_instances().len(), 1, "case=no second instance");
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 2, "case=write then rollback");
    assert_eq!(calls[0].len(), 2, "case=candidate adds new fact");
    assert_eq!(calls[0][0].app_id(), PANE_APP, "case=fact app");
    assert_eq!(calls[0][0].project().as_str(), P1, "case=fact project");
    assert_eq!(calls[1].len(), 1, "case=rollback keeps previous fact");
    assert_eq!(calls[1][0].iid(), &first, "case=previous fact preserved");
}

// IDR-12: a failed close store write fails the action and leaves both the
// store and the running directory record unchanged; a successful close
// deletes the fact before phase `closing` commits.
#[test]
fn idr12_close_deletes_the_fact_before_closing_and_fails_unchanged_on_write_error() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [5; 16], NonZeroU64::MIN)
        .expect("created");
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 1, "case=create wrote fact");
    let tip = host.owner().tip(INSTANCES_STREAM);
    sink.set_fail(true);
    let refused = host.begin_pane_close(iid.as_str());
    assert_eq!(
        refused,
        Err(CloseError::Host(AppHostError::CreationStore)),
        "case=failed fact deletion refuses close"
    );
    assert_eq!(
        field(&host, &iid, "phase"),
        Some(Node::string("running")),
        "case=directory unchanged"
    );
    assert_eq!(
        host.owner().tip(INSTANCES_STREAM),
        tip,
        "case=close committed nothing"
    );
    sink.set_fail(false);
    assert_eq!(host.begin_pane_close(iid.as_str()), Ok(iid.clone()));
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 1, "case=close wrote deletion");
    assert!(calls[0].is_empty(), "case=closed fact deleted");
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("closing")));
    host.finish_close(&iid).expect("close removal commits");
    assert_eq!(record(&host, &iid), None, "case=record removed");
    assert!(sink.take_calls().is_empty(), "case=finish wrote nothing");
}

/// A creation fact of one pane instance in `project`.
fn pane_fact(iid: &InstanceId, package: &DesiredPackage, project: &str) -> CreationFact {
    CreationFact::try_new(
        iid.clone(),
        PANE_APP.to_owned(),
        package.id().to_string(),
        InstanceMode::Pane,
        prj(project),
        String::new(),
    )
    .expect("valid fact")
}

// IM-12, IDR-12: a restored failed pane is visible to last-placement close
// and its close removes the record and fact.
#[test]
fn im12_idr12_restored_failed_pane_closes_on_last_placement() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    let iid = pane_iid([8; 16]);
    host.restore_pane_instance(
        pane_fact(&iid, &pane, P1),
        &projects(&[P1]),
        PaneRestore::Failed,
    )
    .expect("failed restore records the slot");
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("failed")));
    let closed = host.last_placement_closed(&iid);
    assert_eq!(
        closed,
        Ok(Some(HostAction::Stop {
            iid: iid.clone(),
            reason: StopReason::LastPlacementClosed,
        }))
    );
    assert_eq!(record(&host, &iid), None, "case=record removed");
    assert_eq!(
        host.instance_status(iid.as_str()),
        None,
        "case=slot removed"
    );
}

// IDR-12: reconciliation Stop closes a restored failed pane when its
// project is removed, instead of leaving it forever.
#[test]
fn idr12_restored_failed_pane_closes_on_reconcile_stop() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    let iid = pane_iid([9; 16]);
    host.restore_pane_instance(
        pane_fact(&iid, &pane, P1),
        &projects(&[P1]),
        PaneRestore::Failed,
    )
    .expect("failed restore records the slot");
    let applied = host.reconcile(&[], BTreeSet::new(), &mut counter(1));
    assert_eq!(
        applied,
        vec![(
            HostAction::Stop {
                iid: iid.clone(),
                reason: StopReason::ProjectRemoved,
            },
            Ok(()),
        )]
    );
    assert_eq!(record(&host, &iid), None, "case=record removed");
    assert_eq!(
        host.instance_status(iid.as_str()),
        None,
        "case=slot removed"
    );
}

// IDR-13, IDR-18: a failed starting commit rolls back to the full previous
// fact set, and a failing rollback write reports the distinct rollback
// error.
#[test]
fn idr13_idr18_rollback_preserves_facts_and_reports_rollback_failure() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let _first = host
        .create_pane_instance(PANE_APP, P1, [1; 16], counter(2)())
        .expect("first pane");
    sink.take_calls();
    fail_starting_commits(&mut host);
    sink.fail_after(2);
    let created = host.create_pane_instance(PANE_APP, P1, [2; 16], counter(3)());
    assert_eq!(
        created,
        Err(CreateError::Host(AppHostError::CreationStoreRollback)),
        "case=rollback failure reported"
    );
    assert!(host.actual_instances().len() == 1, "case=first kept only");
    assert_eq!(
        host.host_error(),
        Some(&AppHostError::CreationStoreRollback),
        "case=host error"
    );
    assert_eq!(sink.take_calls().len(), 1, "case=only candidate written");
}

// IDR-13: a failed `closing` commit restores the deletion; pre-existing
// facts remain in the rollback write.
#[test]
fn idr13_begin_close_commit_failure_restores_facts_with_neighbors() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let first = host
        .create_pane_instance(PANE_APP, P1, [1; 16], counter(2)())
        .expect("first");
    let second = host
        .create_pane_instance(PANE_APP, P1, [2; 16], counter(3)())
        .expect("second");
    sink.take_calls();
    re_register_directory(
        &mut host,
        2,
        instances_registry_v1().with_stream_validator(NoClosingRecords),
    );
    let refused = host.begin_pane_close(first.as_str());
    assert!(
        matches!(refused, Err(CloseError::Host(AppHostError::Owner(_)))),
        "case=closing failure: {refused:?}"
    );
    assert_eq!(
        field(&host, &first, "phase"),
        Some(Node::string("running")),
        "case=still running"
    );
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 2, "case=delete then rollback");
    assert_eq!(calls[0].len(), 1, "case=deletion left neighbor");
    assert_eq!(calls[0][0].iid(), &second, "case=neighbor kept");
    assert_eq!(calls[1].len(), 2, "case=rollback restored both facts");
    assert!(
        calls[1].iter().any(|fact| fact.iid() == &first),
        "case=closed fact restored"
    );
}

// IDR-13: when neither the `closing` commit nor the removal commit
// succeeds, the fact deletion rolls back and the error is returned to Stop
// and last-placement callers.
#[test]
fn idr13_close_instance_rolls_back_when_both_commits_fail() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [6; 16], NonZeroU64::MIN)
        .expect("created");
    sink.take_calls();
    re_register_directory(
        &mut host,
        2,
        instances_registry_v1().with_stream_validator(RejectClosingAndEmpty),
    );
    let tip = host.owner().tip(INSTANCES_STREAM);
    let applied = host.reconcile(&[], BTreeSet::new(), &mut counter(2));
    assert_eq!(applied.len(), 1, "case=one stop");
    assert!(
        matches!(applied[0].1, Err(AppHostError::Owner(_))),
        "case=stop error: {:?}",
        applied[0].1
    );
    assert_eq!(
        field(&host, &iid, "phase"),
        Some(Node::string("running")),
        "case=directory unchanged"
    );
    assert_eq!(
        host.owner().tip(INSTANCES_STREAM),
        tip,
        "case=no directory commit"
    );
    assert!(
        host.owner()
            .state(&instance_state_stream_name(&iid))
            .is_some(),
        "case=stream kept"
    );
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 2, "case=delete then rollback");
    assert!(
        calls[1].iter().any(|fact| fact.iid() == &iid),
        "case=fact restored"
    );
    let closed = host.last_placement_closed(&iid);
    assert!(
        matches!(closed, Err(AppHostError::Owner(_))),
        "case=last placement error: {closed:?}"
    );
    assert!(record(&host, &iid).is_some(), "case=record kept");
}

// IDR-12: when `closing` committed but removal fails, the fact stays
// deleted and the slot/stream stay consistent with the closing record;
// finish_close can retry the removal.
#[test]
fn idr12_closing_committed_removal_failure_keeps_closing_consistent() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [7; 16], NonZeroU64::MIN)
        .expect("created");
    sink.take_calls();
    re_register_directory(
        &mut host,
        2,
        instances_registry_v1().with_stream_validator(RejectEmptyDirectory),
    );
    let closed = host.last_placement_closed(&iid);
    assert!(
        matches!(closed, Err(AppHostError::Owner(_))),
        "case=removal failure reported: {closed:?}"
    );
    assert_eq!(
        field(&host, &iid, "phase"),
        Some(Node::string("closing")),
        "case=closing record kept"
    );
    let status = host
        .instance_status(iid.as_str())
        .expect("closing slot kept");
    assert_eq!(status.phase, InstancePhase::Closing, "case=slot closing");
    assert!(
        sink.take_calls()
            .last()
            .is_some_and(|facts| facts.is_empty()),
        "case=fact stays deleted"
    );
    re_register_directory(&mut host, 3, instances_registry_v1());
    host.finish_close(&iid).expect("retry removal commits");
    assert_eq!(record(&host, &iid), None, "case=record removed");
    assert_eq!(
        host.instance_status(iid.as_str()),
        None,
        "case=slot removed"
    );
}

// IR-17, IDR-20: a failed removal commit in finish_close keeps the closing
// record and stream; its retry succeeds even while the instance still has a
// placement (explicit closes are never cancelled by attachment).
#[test]
fn idr12_finish_close_removal_failure_is_retryable() {
    let mut host = AppHost::new().expect("host");
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [8; 16], NonZeroU64::MIN)
        .expect("created");
    re_register_directory(
        &mut host,
        2,
        instances_registry_v1().with_stream_validator(RejectEmptyDirectory),
    );
    assert_eq!(host.begin_pane_close(iid.as_str()), Ok(iid.clone()));
    let finished = host.finish_close(&iid);
    assert!(
        matches!(finished, Err(AppHostError::Owner(_))),
        "case=removal failure: {finished:?}"
    );
    assert_eq!(field(&host, &iid, "phase"), Some(Node::string("closing")));
    assert!(
        host.owner()
            .state(&instance_state_stream_name(&iid))
            .is_some(),
        "case=stream kept"
    );
    assert!(host.has_pending_closes(), "case=pending close queued");
    assert!(host.host_error().is_some(), "case=failure surfaced");
    re_register_directory(&mut host, 3, instances_registry_v1());
    assert_eq!(
        host.retry_pending_closes(|_| true),
        0,
        "case=attached explicit close still retries"
    );
    assert_eq!(record(&host, &iid), None, "case=record removed");
    assert_eq!(
        host.instance_status(iid.as_str()),
        None,
        "case=slot removed"
    );
}

// IM-12: a last-placement close whose store write fails is retried later
// instead of being lost.
#[test]
fn last_placement_store_failure_is_retried() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [9; 16], NonZeroU64::MIN)
        .expect("created");
    sink.set_fail(true);
    let failed = host.last_placement_closed(&iid);
    assert!(
        matches!(failed, Err(AppHostError::CreationStore)),
        "case=store failure reported: {failed:?}"
    );
    assert!(record(&host, &iid).is_some(), "case=still present");
    sink.set_fail(false);
    assert_eq!(
        host.retry_pending_closes(|_| false),
        0,
        "case=retry completes"
    );
    assert_eq!(record(&host, &iid), None, "case=closed on retry");
    assert_eq!(
        host.retry_pending_closes(|_| false),
        0,
        "case=nothing pending"
    );
}

// IDR-11, IR-11: a random create iid colliding with a pending stored fact
// is refused as taken instead of writing a duplicate store record; later
// creates still preserve the pending fact.
#[test]
fn create_rejects_an_iid_held_by_a_pending_fact() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(
        std::slice::from_ref(&pane),
        projects(&[P1]),
        &mut counter(1),
    );
    let pending_iid = pane_iid([0x44; 16]);
    let pending = pane_fact(&pending_iid, &pane, P1);
    host.set_pending_creation_facts(std::slice::from_ref(&pending));
    let refused = host.create_pane_instance(PANE_APP, P1, [0x44; 16], counter(2)());
    assert_eq!(
        refused,
        Err(CreateError::Refused(CreateRefusal::IidTaken)),
        "case=pending collision"
    );
    assert!(sink.take_calls().is_empty(), "case=no write on collision");
    let created = host
        .create_pane_instance(PANE_APP, P1, [0x45; 16], counter(3)())
        .expect("new iid");
    assert_ne!(created, pending_iid, "case=distinct iid");
    let calls = sink.take_calls();
    assert_eq!(calls.len(), 1, "case=new fact written once");
    assert_eq!(calls[0].len(), 2, "case=pending fact preserved");
    assert!(
        calls[0].iter().any(|fact| fact.iid() == &pending_iid),
        "case=pending fact kept"
    );
}

// IDR-13: a scoped Stop whose directory commits fail must not trigger a
// creation-fact rollback write that was never preceded by a deletion.
#[test]
fn scoped_stop_failure_does_not_roll_back_facts() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let worker = package(WORKER_APP, InstanceMode::Worker, "1.0.0", false);
    host.reconcile(&[worker], projects(&[P1]), &mut counter(1));
    assert!(sink.take_calls().is_empty(), "case=no scoped fact");
    re_register_directory(
        &mut host,
        2,
        instances_registry_v1().with_stream_validator(RejectClosingAndEmpty),
    );
    sink.set_fail(true);
    let applied = host.reconcile(&[], BTreeSet::new(), &mut counter(2));
    assert_eq!(applied.len(), 1, "case=one stop");
    assert!(
        matches!(applied[0].1, Err(AppHostError::Owner(_))),
        "case=owner error not rollback: {:?}",
        applied[0].1
    );
    assert!(sink.take_calls().is_empty(), "case=no rollback write");
    assert!(
        record(&host, &worker_iid()).is_some(),
        "case=scoped record kept"
    );
}

// IM-12: a pending last-placement close is cancelled when the instance
// still has a placement again.
#[test]
fn last_placement_retry_cancels_when_the_instance_is_attached() {
    let sink = RecordingSink::new();
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(&sink))));
    let pane = package(PANE_APP, InstanceMode::Pane, "1.0.0", false);
    host.reconcile(&[pane], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [10; 16], NonZeroU64::MIN)
        .expect("created");
    sink.set_fail(true);
    assert!(
        host.last_placement_closed(&iid).is_err(),
        "case=queued on failure"
    );
    sink.set_fail(false);
    sink.take_calls();
    let cancelled = host.retry_pending_closes(|attached| attached == &iid);
    assert_eq!(cancelled, 0, "case=cancelled without close");
    assert!(record(&host, &iid).is_some(), "case=record kept");
    assert!(sink.take_calls().is_empty(), "case=no fact write");
}

/// A pane package declaring a spawn template, so its instances use processes.
fn process_package() -> DesiredPackage {
    let shell = SpawnTemplate::try_new("shell".to_owned(), vec!["/bin/sh".to_owned()], Vec::new())
        .expect("valid template");
    let manifest = Manifest::try_new_with_capabilities(
        PANE_APP.to_owned(),
        "1.0.0",
        "lattice:app@1.1.0",
        InstanceMode::Pane,
        Runner::Wasm,
        Vec::new(),
        vec![shell],
        Vec::new(),
        Vec::new(),
    )
    .expect("valid manifest");
    let id = PackageId::of_bytes(b"process@1.0.0");
    let factory = Arc::new(TestFactory { traps: false });
    DesiredPackage::new(id, manifest, 1, Registry::new, factory)
}

fn process_pane(sink: &Rc<RecordingSink>) -> (AppHost, InstanceId) {
    let mut host = AppHost::new().expect("host");
    host.set_creation_fact_sink(Box::new(SharedSink(Rc::clone(sink))));
    host.reconcile(&[process_package()], projects(&[P1]), &mut counter(1));
    let iid = host
        .create_pane_instance(PANE_APP, P1, [11; 16], NonZeroU64::MIN)
        .expect("created");
    assert!(host.pane_instance_uses_process(iid.as_str()));
    (host, iid)
}

fn queued_modes(host: &mut AppHost) -> Vec<PaneCloseMode> {
    let queued = host.take_pending_proc_closes();
    queued.into_iter().map(|(_, mode)| mode).collect()
}

// WSPC-51, IM-12: a kill whose store write failed retries as a kill.
#[test]
fn wspc51_retried_last_placement_kill_stays_a_kill() {
    let sink = RecordingSink::new();
    let (mut host, iid) = process_pane(&sink);
    sink.set_fail(true);
    let failed = host.last_placement_closed_with(&iid, PaneCloseMode::Kill);
    assert!(failed.is_err(), "case=store failure reported: {failed:?}");
    sink.set_fail(false);
    assert_eq!(host.retry_pending_closes(|_| false), 0);
    assert_eq!(queued_modes(&mut host), [PaneCloseMode::Kill]);
}

// WSPC-51: a later close never downgrades a kill awaiting its retry.
#[test]
fn wspc51_pending_kill_is_not_downgraded_by_a_later_close() {
    let sink = RecordingSink::new();
    let (mut host, iid) = process_pane(&sink);
    sink.set_fail(true);
    assert!(
        host.last_placement_closed_with(&iid, PaneCloseMode::Kill)
            .is_err()
    );
    assert!(host.last_placement_closed(&iid).is_err());
    sink.set_fail(false);
    assert_eq!(host.retry_pending_closes(|_| false), 0);
    assert_eq!(queued_modes(&mut host), [PaneCloseMode::Kill]);
}

// WSPC-51: a kill upgrades an instance already closing gracefully.
#[test]
fn wspc51_last_placement_kill_upgrades_a_closing_instance() {
    let sink = RecordingSink::new();
    let (mut host, iid) = process_pane(&sink);
    host.begin_pane_close(iid.as_str()).expect("closing");
    assert_eq!(queued_modes(&mut host), [PaneCloseMode::Close]);
    host.last_placement_closed_with(&iid, PaneCloseMode::Kill)
        .expect("upgrade");
    assert_eq!(queued_modes(&mut host), [PaneCloseMode::Kill]);
    host.requeue_proc_close(&iid);
    assert_eq!(
        queued_modes(&mut host),
        [PaneCloseMode::Kill],
        "case=requeue"
    );
}
