//! R9 worker process wiring end to end: a real in-process `latticed-proc`
//! server, the terminal 1.1 runner, PTY output as process events into
//! committed state, input/resize, signal, shell exit finish with placement
//! removal, journal replay after a worker restart (exact and degraded), and
//! daemon loss failing process instances (PR-44 to PR-67, WH-54 to WH-60,
//! IDR-25 to IDR-29, WSPC-43/44).
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "deterministic integration harness failures are test failures"
)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read as _, Write as _};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use common::{PROJECT, World};
use lattice_app_host::InstancePhase;
use lattice_app_package::Package;
use lattice_app_runtime::{InstanceStore, StateSchema, WorkerRuntime, WorkspaceStore};
use lattice_input_events::KeyName;
use lattice_package_cache::{FsStore, PackageCache};
use lattice_proc_client::ProcClient;
use lattice_proc_host::{
    DaemonProcessHost, EntrySnapshotKind, ProcHostConfig, ProcMessage, ProcService, SpawnTemplate,
    journal_from_iid, read_recovery_snapshot,
};
use lattice_proc_ipc::CloseMode;
use lattice_sync_state::encode_node;
use lattice_terminal_common::{
    KeyAction, ScrollbackBeforeRequest, TermKeyRequest, TermPasteRequest, TermResizeRequest,
    TerminalState, decode_terminal_state,
};
use lattice_terminal_package::{APP_ID, PACKAGE_BYTES, SCHEMA_VERSION, terminal_registry};
use lattice_wasm_engine::{EngineLimits, ProcessHost, ProcessTransactionMode, WasmEngine};
use lattice_wasm_runtime::{IntentResult, ProcRef, Signal, Size, decode_intent_result};
use lattice_workspace::{
    InstanceCloseResponse, InstanceCreateResponse, InstanceId, METHOD_PLACEMENT_ATTACH,
    METHOD_PLACEMENT_DETACH, METHOD_SESSION_CREATE, METHOD_TAB_CLOSE, METHOD_TAB_CREATE,
    METHOD_TAB_KILL, PlacementAttachRequest, PlacementAttachResponse, PlacementDetachRequest,
    PlacementDetachResponse, SessionCreateRequest, SessionCreateResponse, TabCloseRequest,
    TabCloseResponse, TabCreateRequest, TabCreateResponse, TabKillRequest, TabKillResponse,
    WORKSPACE_STREAM, decode_canonical, encode_canonical, instance_state_stream_name,
};

/// Process daemons in one test binary reap with `waitpid(-1)`; running
/// daemon cases concurrently in one process would let one test daemon reap
/// another's child. One serial guard keeps the in-process daemons isolated.
#[expect(
    clippy::disallowed_types,
    reason = "serialize in-process waitpid(-1) daemon tests; no production code"
)]
static TEST_DAEMON_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial_daemon() -> std::sync::MutexGuard<'static, ()> {
    TEST_DAEMON_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// In-process process daemon on a temp socket; stops via the stop channel.
struct ProcDaemon {
    socket: PathBuf,
    trigger: Option<UnixStream>,
    handle: Option<JoinHandle<()>>,
}

impl ProcDaemon {
    fn start(dir: &Path) -> Self {
        let runtime = dir.join("run");
        std::fs::create_dir_all(&runtime).expect("runtime dir");
        let socket = runtime.join("proc.sock");
        let listener = UnixListener::bind(&socket).expect("bind proc socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let (stop, trigger) = lattice_proc_daemon::stop_channel().expect("stop channel");
        let handle = thread::spawn(move || {
            if lattice_proc_daemon::run_server(listener, stop).is_err() {
                // The test observes a failed server through its socket.
            }
        });
        Self {
            socket,
            trigger: Some(trigger),
            handle: Some(handle),
        }
    }

    fn stop(&mut self) {
        if let Some(mut trigger) = self.trigger.take()
            && trigger.write_all(&[1]).is_err()
        {
            // Best effort: the server may already be gone.
        }
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            // Server thread panicked; the test observes it through the socket.
        }
    }
}

impl Drop for ProcDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Harness {
    dir: tempfile::TempDir,
    daemon: ProcDaemon,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let daemon = ProcDaemon::start(dir.path());
        Self { dir, daemon }
    }

    fn runtime(&self) -> WorkerRuntime<FsStore> {
        let package = Package::decode(PACKAGE_BYTES).expect("terminal package");
        self.runtime_for(&package, APP_ID, SCHEMA_VERSION, terminal_registry)
    }

    fn runtime_for(
        &self,
        package: &Package,
        app_id: &str,
        schema_version: u32,
        registry: fn() -> lattice_sync_state::Registry,
    ) -> WorkerRuntime<FsStore> {
        let package_id = package.id();
        let bytes = package.encode();
        let store = FsStore::open(self.dir.path().join("packages")).expect("fs store");
        let (mut cache, _) = PackageCache::open(store).expect("cache");
        cache.install(&package_id, &bytes).expect("install package");
        let (instances, facts) = InstanceStore::load(self.dir.path()).expect("instance store");
        let (workspace, tree) = WorkspaceStore::load(self.dir.path()).expect("workspace store");
        let engine = WasmEngine::new(EngineLimits::default()).expect("engine");
        let mut runtime =
            WorkerRuntime::new_workspace_store(cache, engine, workspace, tree).expect("runtime");
        runtime.register_schema(
            app_id,
            StateSchema {
                schema_version,
                registry,
            },
        );
        let mut runtime = runtime.with_instance_store(instances, facts);
        runtime.set_projects(BTreeSet::from([
            lattice_app_host::ProjectId::new(PROJECT).expect("project")
        ]));
        runtime.set_project_folders(BTreeMap::from([(
            PROJECT.to_owned(),
            self.dir.path().to_string_lossy().into_owned(),
        )]));
        runtime
            .attach_proc_socket(self.daemon.socket.clone())
            .expect("attach proc daemon");
        runtime
    }

    fn world(&self) -> World<FsStore> {
        let package = Package::decode(PACKAGE_BYTES).expect("terminal package");
        World::connect(self.runtime(), &[package])
    }

    fn world_for(
        &self,
        package: &Package,
        app_id: &str,
        schema_version: u32,
        registry: fn() -> lattice_sync_state::Registry,
    ) -> World<FsStore> {
        let runtime = self.runtime_for(package, app_id, schema_version, registry);
        World::connect(runtime, std::slice::from_ref(package))
    }
}

fn create_app(world: &mut World<FsStore>, app_id: &str) -> InstanceId {
    let started = Instant::now();
    loop {
        match world.create_in(app_id, PROJECT) {
            InstanceCreateResponse::Ok(iid) => return InstanceId::new(&iid).expect("iid"),
            InstanceCreateResponse::Error(lattice_workspace::InstanceError::UnknownApp) => {}
            InstanceCreateResponse::Error(error) => panic!("create refused: {error:?}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "case=terminal-provisioned"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn create_terminal(world: &mut World<FsStore>) -> InstanceId {
    create_app(world, APP_ID)
}

fn wait_until(
    world: &mut World<FsStore>,
    case: &str,
    mut done: impl FnMut(&World<FsStore>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if done(world) {
            return;
        }
        assert!(Instant::now() < deadline, "case={case} timed out");
        world.step();
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_running(world: &mut World<FsStore>, iid: &InstanceId) {
    wait_until(world, "terminal-running", |world| {
        world.worker.phase(iid) == Some(InstancePhase::Running)
    });
}

fn terminal_state(world: &World<FsStore>, iid: &InstanceId) -> Option<TerminalState> {
    let stream = instance_state_stream_name(iid);
    let node = world.worker.runtime.host().owner().state(&stream)?;
    decode_terminal_state(&encode_node(node)).ok()
}

fn terminal_text(world: &World<FsStore>, iid: &InstanceId) -> Option<String> {
    let state = terminal_state(world, iid)?;
    let mut text = String::new();
    for row in state.snapshot().rows() {
        for run in row.runs() {
            text.push_str(run.text());
        }
        text.push('\n');
    }
    Some(text)
}

fn terminal_size(world: &World<FsStore>, iid: &InstanceId) -> Option<(u32, u32)> {
    let state = terminal_state(world, iid)?;
    Some((
        state.snapshot().size().cols(),
        state.snapshot().size().rows(),
    ))
}

fn paste(world: &mut World<FsStore>, iid: &InstanceId, text: &str) -> Option<IntentResult> {
    let method = format!("app.{APP_ID}.{}.paste", iid.as_str());
    let payload = TermPasteRequest::new(text.to_owned()).encode();
    let bytes = world.call(&method, payload)?;
    Some(decode_intent_result(&bytes).expect("intent result"))
}

fn probe(
    world: &mut World<FsStore>,
    iid: &InstanceId,
    action: &str,
    payload: Vec<u8>,
) -> Option<IntentResult> {
    let method = format!("app.{APP_ID}.{}.{action}", iid.as_str());
    let bytes = world.call(&method, payload)?;
    Some(decode_intent_result(&bytes).expect("intent result"))
}

fn attach_placement(world: &mut World<FsStore>, iid: &InstanceId) -> String {
    open_tab_with(world, iid).1
}

/// Creates a session and tab holding one placement of `iid`, returning the
/// tab id and the placement id.
fn open_tab_with(world: &mut World<FsStore>, iid: &InstanceId) -> (String, String) {
    let session_request = SessionCreateRequest {
        project: PROJECT.to_owned(),
        title: "Build".to_owned(),
    };
    let bytes = world
        .call(METHOD_SESSION_CREATE, encode_canonical(&session_request))
        .expect("session answer");
    let SessionCreateResponse::Ok(session) = decode_canonical(&bytes).expect("session decode")
    else {
        panic!("session refused");
    };
    let tab_request = TabCreateRequest {
        session,
        title: "Main".to_owned(),
    };
    let bytes = world
        .call(METHOD_TAB_CREATE, encode_canonical(&tab_request))
        .expect("tab answer");
    let TabCreateResponse::Ok(tab) = decode_canonical(&bytes).expect("tab decode") else {
        panic!("tab refused");
    };
    let placement = attach_to_tab(world, &tab, iid);
    (tab, placement)
}

/// Places `iid` in `tab` and waits for the workspace to list it.
fn attach_to_tab(world: &mut World<FsStore>, tab: &str, iid: &InstanceId) -> String {
    let attach_request = PlacementAttachRequest {
        tab: tab.to_owned(),
        instance: iid.as_str().to_owned(),
    };
    let bytes = world
        .call(METHOD_PLACEMENT_ATTACH, encode_canonical(&attach_request))
        .expect("attach answer");
    let placement =
        match decode_canonical::<PlacementAttachResponse>(&bytes).expect("attach decode") {
            PlacementAttachResponse::Ok(placement) => placement,
            PlacementAttachResponse::Error(error) => panic!("attach refused: {error:?}"),
        };
    wait_until(world, "workspace-placement", |world| {
        let Some(node) = world.worker.runtime.host().owner().state(WORKSPACE_STREAM) else {
            return false;
        };
        format!("{node:?}").contains(iid.as_str())
    });
    placement
}

fn detach_placement(world: &mut World<FsStore>, placement: &str) {
    let request = PlacementDetachRequest {
        placement: placement.to_owned(),
    };
    let bytes = world
        .call(METHOD_PLACEMENT_DETACH, encode_canonical(&request))
        .expect("detach answer");
    assert!(
        matches!(
            decode_canonical::<PlacementDetachResponse>(&bytes).expect("detach decode"),
            PlacementDetachResponse::Ok
        ),
        "case=detached"
    );
}

fn workspace_has_iid(world: &World<FsStore>, iid: &InstanceId) -> bool {
    world
        .worker
        .runtime
        .host()
        .owner()
        .state(WORKSPACE_STREAM)
        .is_some_and(|node| format!("{node:?}").contains(iid.as_str()))
}

fn journal_exists(harness: &Harness, iid: &InstanceId) -> bool {
    let journal = journal_from_iid(iid.as_str()).expect("journal id");
    let mut client = ProcClient::connect(&harness.daemon.socket).expect("client");
    client
        .list()
        .expect("list")
        .iter()
        .any(|info| info.journal() == journal)
}

/// Polls the journal end offset until two consecutive reads agree and the
/// shell has settled.
fn quiet_end_off(
    client: &mut ProcClient,
    journal: lattice_proc_ipc::JournalId,
) -> lattice_proc_ipc::Offset {
    let mut previous = None;
    for _ in 0..100 {
        let journals = client.list().expect("list");
        let end = journals
            .iter()
            .find(|info| info.journal() == journal)
            .map(|info| info.end_off())
            .expect("journal");
        if previous == Some(end) {
            return end;
        }
        previous = Some(end);
        thread::sleep(Duration::from_millis(20));
    }
    previous.expect("journal end")
}

fn wait_marker(world: &mut World<FsStore>, iid: &InstanceId, marker: &str) {
    world.until("terminal-output", |world| {
        terminal_text(world, iid).is_some_and(|text| text.contains(marker))
    });
}

fn journal_output(harness: &Harness, iid: &InstanceId) -> Vec<u8> {
    let journal = journal_from_iid(iid.as_str()).expect("journal id");
    let Some(snapshot) =
        read_recovery_snapshot(&harness.daemon.socket, journal).expect("recovery snapshot")
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in snapshot.entries() {
        if let EntrySnapshotKind::Output { bytes } = entry.kind() {
            out.extend_from_slice(bytes);
        }
    }
    out
}

fn wait_journal_marker(
    world: &mut World<FsStore>,
    harness: &Harness,
    iid: &InstanceId,
    marker: &str,
) {
    wait_until(world, "journal-output", |_| {
        String::from_utf8_lossy(&journal_output(harness, iid)).contains(marker)
    });
}

fn assert_same_shell_process(harness: &Harness, iid: &InstanceId) {
    let journal = journal_from_iid(iid.as_str()).expect("journal");
    let snapshot = read_recovery_snapshot(&harness.daemon.socket, journal)
        .expect("snapshot")
        .expect("journal");
    let record = snapshot.processes().first().expect("process record");
    assert_eq!(record.proc(), 1, "case=same-proc");
    assert_eq!(record.epoch(), 1, "case=same-epoch");
    assert!(record.exit().is_none(), "case=shell-still-live");
}

fn spawn_template(name: &str, script: &str) -> SpawnTemplate {
    SpawnTemplate::try_new(
        name.to_owned(),
        vec!["/bin/sh".to_owned(), "-c".to_owned(), script.to_owned()],
        Vec::new(),
    )
    .expect("template")
}

fn call_app_intent(
    world: &mut World<FsStore>,
    app_id: &str,
    iid: &InstanceId,
    action: &str,
    payload: Vec<u8>,
) -> Option<IntentResult> {
    let method = format!("app.{app_id}.{}.{action}", iid.as_str());
    let bytes = world.call(&method, payload)?;
    Some(decode_intent_result(&bytes).expect("intent result"))
}

#[test]
fn terminal_runs_through_daemon_events_input_resize_and_exit_prunes_placement() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    attach_placement(&mut world, &iid);

    assert_eq!(
        paste(&mut world, &iid, "printf LATTICE_READY_MARKER; echo\n"),
        Some(IntentResult::Ok),
        "case=paste-ok"
    );
    wait_marker(&mut world, &iid, "LATTICE_READY_MARKER");

    assert_eq!(
        probe(
            &mut world,
            &iid,
            "resize",
            TermResizeRequest::new(100, 40).encode()
        ),
        Some(IntentResult::Ok),
        "case=resize-ok"
    );
    wait_until(&mut world, "terminal-resized", |world| {
        terminal_size(world, &iid) == Some((100, 40))
    });

    let state = terminal_state(&world, &iid).expect("terminal state");
    let query_method = format!("app.{APP_ID}.{}.scrollback_before", iid.as_str());
    let query = ScrollbackBeforeRequest::new(state.epoch(), state.next_seq(), 4).encode();
    let bytes = world.call(&query_method, query).expect("query answers");
    assert!(
        decode_intent_result(&bytes).is_err(),
        "case=query-raw-response"
    );

    assert_eq!(
        paste(&mut world, &iid, "exit\n"),
        Some(IntentResult::Ok),
        "case=exit-paste-ok"
    );
    wait_until(&mut world, "instance-removed", |world| {
        !world.worker.has_record(&iid)
    });
    let workspace_has_iid = world
        .worker
        .runtime
        .host()
        .owner()
        .state(WORKSPACE_STREAM)
        .is_some_and(|node| format!("{node:?}").contains(iid.as_str()));
    assert!(!workspace_has_iid, "case=placement-pruned");

    let journal = journal_from_iid(iid.as_str()).expect("journal id");
    let mut client = ProcClient::connect(&harness.daemon.socket).expect("client");
    let journals = client.list().expect("list");
    assert!(
        journals.iter().all(|info| info.journal() != journal),
        "case=journal-dropped"
    );
}

#[test]
fn signal_reaches_the_running_session() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = "00000000000000000000000000000042";
    let template = SpawnTemplate::try_new(
        "shell".to_owned(),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "exec sleep 30".to_owned(),
        ],
        Vec::new(),
    )
    .expect("template");
    let config = ProcHostConfig::try_new(
        harness.daemon.socket.clone(),
        iid.to_owned(),
        vec![template],
        harness.dir.path().to_string_lossy().into_owned(),
        "/bin/sh".to_owned(),
        None,
    )
    .expect("config");
    let mut host = DaemonProcessHost::new(config).expect("host");
    host.begin_transaction(ProcessTransactionMode::Live);
    let proc = host
        .spawn("shell", Size::try_new(80, 24).expect("size"))
        .expect("spawn reserve");
    assert_eq!(proc, ProcRef::try_new(1, 1).expect("proc ref"));
    let size = Size::try_new(90, 30).expect("size");
    host.resize(proc, size).expect("resize");
    host.signal(proc, Signal::Kill).expect("signal");
    host.commit_transaction().expect("commit");

    let journal = journal_from_iid(iid).expect("journal");
    let mut client = ProcClient::connect(&harness.daemon.socket).expect("client");
    client.wait(journal).expect("waited");
    let journals = client.list().expect("list");
    let info = journals
        .iter()
        .find(|info| info.journal() == journal)
        .expect("journal");
    let record = info.processes().first().expect("process record");
    assert!(record.exit().is_some(), "case=exit-record");
}

#[test]
fn journal_replay_restores_exact_terminal_state_after_worker_restart() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = {
        let mut world = harness.world();
        let iid = create_terminal(&mut world);
        wait_running(&mut world, &iid);
        assert_eq!(
            paste(&mut world, &iid, "printf REPLAY_EXACT_MARKER; echo\n"),
            Some(IntentResult::Ok)
        );
        wait_marker(&mut world, &iid, "REPLAY_EXACT_MARKER");
        iid
    };

    let mut world = harness.world();
    wait_until(&mut world, "replayed-running", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Running)
            && terminal_text(world, &iid).is_some_and(|text| text.contains("REPLAY_EXACT_MARKER"))
    });
}

#[test]
fn trimmed_journal_replay_enters_degraded_after_running() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = {
        let mut world = harness.world();
        let iid = create_terminal(&mut world);
        wait_running(&mut world, &iid);
        assert_eq!(
            paste(&mut world, &iid, "printf TRIM_MARKER; echo\n"),
            Some(IntentResult::Ok)
        );
        wait_marker(&mut world, &iid, "TRIM_MARKER");
        iid
    };
    let journal = journal_from_iid(iid.as_str()).expect("journal");
    let mut client = ProcClient::connect(&harness.daemon.socket).expect("client");
    let end_off = quiet_end_off(&mut client, journal);
    let start_off = client.trim(journal, end_off).expect("trim");
    assert!(
        start_off >= end_off,
        "case=trimmed start={start_off:?} end={end_off:?}"
    );

    let mut service = ProcService::connect(harness.daemon.socket.clone(), 1).expect("svc");
    let snapshots = service.recovery_snapshots().expect("snapshots");
    let snapshot = snapshots.get(iid.as_str()).expect("journal snapshot");
    assert!(snapshot.gap(), "case=gap-observed");
    assert!(snapshot.start_off() > 0, "case=trimmed-prefix");
    drop(service);

    let mut world = harness.world();
    wait_until(&mut world, "replayed-degraded", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Degraded)
    });
    assert!(
        terminal_text(&world, &iid).is_some(),
        "case=recovered-state-present"
    );
}

#[test]
fn replay_template_mismatch_fails_the_restored_instance() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = "00000000000000000000000000000033";
    let journal = journal_from_iid(iid).expect("journal");
    let mut client = ProcClient::connect(&harness.daemon.socket).expect("client");
    client
        .open(journal, b"", lattice_proc_ipc::PROC_MIN_JOURNAL_BUDGET)
        .expect("open");
    let spec = lattice_proc_ipc::SpawnSpec::try_new(
        journal,
        "other".to_owned(),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "exec sleep 30".to_owned(),
        ],
        Vec::new(),
        harness.dir.path().to_string_lossy().into_owned(),
        80,
        24,
        lattice_proc_ipc::ProcId::try_new(1).expect("proc"),
        lattice_proc_ipc::Epoch::try_new(1).expect("epoch"),
    )
    .expect("spawn spec");
    client.spawn(&spec).expect("spawn");
    drop(client);
    let package = Package::decode(PACKAGE_BYTES).expect("package");
    let store = std::fs::read_to_string(
        harness
            .dir
            .path()
            .join(lattice_app_runtime::IDIR_STORE_FILE),
    );
    assert!(store.is_err(), "case=no-preexisting-store");
    std::fs::write(
        harness
            .dir
            .path()
            .join(lattice_app_runtime::IDIR_STORE_FILE),
        format!(
            "[[instances]]\niid = \"{iid}\"\napp = \"{APP_ID}\"\npackage = \"{}\"\nmode = \"pane\"\nproject = \"{PROJECT}\"\nparams = \"\"\n",
            package.id()
        ),
    )
    .expect("write facts");
    let mut world = harness.world();
    wait_until(&mut world, "mismatch-failed", |world| {
        world.worker.phase(&InstanceId::new(iid).expect("iid")) == Some(InstancePhase::Failed)
    });
    assert!(
        world.worker.has_record(&InstanceId::new(iid).expect("iid")),
        "case=failed-record-visible"
    );
}

#[test]
fn process_daemon_loss_fails_process_instances_without_respawn() {
    let _serial = serial_daemon();
    let mut harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    harness.daemon.stop();
    for _ in 0..5 {
        world.step();
    }
    assert_eq!(
        world.worker.phase(&iid),
        Some(InstancePhase::Running),
        "case=bounded-backoff-before-failed"
    );
    wait_until(&mut world, "process-instance-failed", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Failed)
    });
    for _ in 0..100 {
        world.step();
    }
    assert_eq!(world.worker.phase(&iid), Some(InstancePhase::Failed));
    assert!(world.worker.has_record(&iid), "case=failed-record-stays");
    let _ = world.worker.runtime.host().owner().state(WORKSPACE_STREAM);
}

#[test]
fn explicit_close_routes_daemon_close_wait_drop_and_prunes_placement() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    assert_eq!(
        world.close(&iid),
        InstanceCloseResponse::Ok,
        "case=close-ok"
    );
    wait_until(&mut world, "close-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

#[test]
fn last_placement_detach_closes_process_instance_and_cleans_up() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let placement = attach_placement(&mut world, &iid);
    detach_placement(&mut world, &placement);
    wait_until(&mut world, "detach-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-absent");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

#[test]
fn reconcile_stop_closes_process_instance_through_daemon() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    world.worker.runtime.set_projects(BTreeSet::new());
    wait_until(&mut world, "stop-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

#[test]
fn explicit_kill_sends_sigkill_and_closes_process_instance() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    assert_eq!(
        paste(&mut world, &iid, "trap '' HUP; echo IGNORES_HUP\n"),
        Some(IntentResult::Ok)
    );
    wait_marker(&mut world, &iid, "IGNORES_HUP");
    world
        .worker
        .runtime
        .kill_pane_instance(iid.as_str())
        .expect("kill requested");
    wait_until(&mut world, "kill-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

fn capability_package() -> Package {
    const CAPABILITY_RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/capability-runner.component.wasm");
    let manifest = r#"
id = "dev.lattice.capability"
version = "0.1.0"
api = "lattice:app@1.1.0"
instance_mode = "pane"
runner = "wasm"

[[spawn]]
name = "shell"
argv = ["/bin/sh"]
"#;
    let package = lattice_app_package_build::build_package(
        manifest,
        Some(CAPABILITY_RUNNER.to_vec()),
        b"viewer".to_vec(),
    )
    .expect("capability package");
    Package::decode(&package.encode()).expect("decode capability package")
}

fn shell_trap_package() -> Package {
    const RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/shell-trap-runner.component.wasm");
    let manifest = r#"
id = "dev.lattice.shelltrap"
version = "0.1.0"
api = "lattice:app@1.1.0"
instance_mode = "pane"
runner = "wasm"

[[spawn]]
name = "shell"
argv = ["/bin/sh"]
"#;
    let package = lattice_app_package_build::build_package(
        manifest,
        Some(RUNNER.to_vec()),
        b"viewer".to_vec(),
    )
    .expect("shell trap package");
    Package::decode(&package.encode()).expect("decode shell trap package")
}

fn async_process_package() -> Package {
    const RUNNER: &[u8] =
        include_bytes!("../../wasm-engine/fixtures/bin/async-process-runner.component.wasm");
    let manifest = r#"
id = "dev.lattice.asyncproc"
version = "0.1.0"
api = "lattice:app@1.3.0"
instance_mode = "pane"
runner = "wasm"
queries = ["proc"]

[[spawn]]
name = "shell"
argv = ["/bin/sh"]
"#;
    let package = lattice_app_package_build::build_package(
        manifest,
        Some(RUNNER.to_vec()),
        b"viewer".to_vec(),
    )
    .expect("async process package");
    Package::decode(&package.encode()).expect("decode async process package")
}

#[test]
fn v1_3_async_process_runner_spawns_through_worker_runtime() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let package = async_process_package();
    let app_id = "dev.lattice.asyncproc";
    let mut world = harness.world_for(&package, app_id, 1, lattice_sync_state::Registry::new);
    let iid = create_app(&mut world, app_id);
    wait_running(&mut world, &iid);
    let spawn_method = format!("app.{app_id}.{}.spawn", iid.as_str());
    let bytes = world
        .call(&spawn_method, Vec::new())
        .expect("spawn answers");
    assert_eq!(decode_intent_result(&bytes), Ok(IntentResult::Ok));
    assert!(journal_exists(&harness, &iid), "case=journal-opened");
    let query_method = format!("app.{app_id}.{}.proc", iid.as_str());
    let bytes = world
        .call(&query_method, Vec::new())
        .expect("query answers");
    let text = String::from_utf8(bytes.to_vec()).expect("utf8 proc ref");
    assert!(text.contains(':'), "case=proc-ref response={text}");
}

#[tokio::test(flavor = "current_thread")]
async fn v1_3_async_process_runner_exports_run_inside_current_thread_tokio_runtime() {
    // The harness polls its futures manually with a no-op waker, so keep the
    // runtime task unconstrained rather than exhausting tokio's cooperative
    // budget across nested channel polls.
    tokio::task::unconstrained(async {
        let _serial = serial_daemon();
        let harness = Harness::new();
        let package = async_process_package();
        let app_id = "dev.lattice.asyncproc";
        let mut world = harness.world_for(&package, app_id, 1, lattice_sync_state::Registry::new);
        let iid = create_app(&mut world, app_id);
        wait_running(&mut world, &iid);
        let spawn_method = format!("app.{app_id}.{}.spawn", iid.as_str());
        let bytes = world
            .call(&spawn_method, Vec::new())
            .expect("spawn answers");
        assert_eq!(decode_intent_result(&bytes), Ok(IntentResult::Ok));
        assert!(journal_exists(&harness, &iid), "case=journal-opened");
        let query_method = format!("app.{app_id}.{}.proc", iid.as_str());
        let bytes = world
            .call(&query_method, Vec::new())
            .expect("query answers");
        let text = String::from_utf8(bytes.to_vec()).expect("utf8 proc ref");
        assert!(text.contains(':'), "case=proc-ref response={text}");
    })
    .await;
}

#[test]
fn process_granted_runner_that_never_spawns_stays_running() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let package = capability_package();
    let app_id = "dev.lattice.capability";
    let mut world = harness.world_for(&package, app_id, 1, lattice_sync_state::Registry::new);
    let iid = create_app(&mut world, app_id);
    wait_running(&mut world, &iid);
    for _ in 0..200 {
        world.step();
    }
    assert_eq!(
        world.worker.phase(&iid),
        Some(InstancePhase::Running),
        "case=non-spawning-stays-running"
    );
    assert!(journal_exists(&harness, &iid), "case=journal-opened");
}

#[test]
fn stalled_pty_input_queue_overflows_then_drains() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = "00000000000000000000000000000061";
    let template = SpawnTemplate::try_new(
        "shell".to_owned(),
        vec![
            "/bin/sh".to_owned(),
            "-c".to_owned(),
            "sleep 1; cat >/dev/null".to_owned(),
        ],
        Vec::new(),
    )
    .expect("template");
    let config = ProcHostConfig::try_new(
        harness.daemon.socket.clone(),
        iid.to_owned(),
        vec![template],
        harness.dir.path().to_string_lossy().into_owned(),
        "/bin/sh".to_owned(),
        None,
    )
    .expect("config");
    let mut host = DaemonProcessHost::new(config).expect("host");
    host.begin_transaction(ProcessTransactionMode::Live);
    let proc = host
        .spawn("shell", Size::try_new(80, 24).expect("size"))
        .expect("spawn reserve");
    host.commit_transaction().expect("spawn commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(proc, &vec![b'a'; 65_536])
        .expect("queue full bound write at call");
    host.commit_transaction().expect("input commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    assert_eq!(
        host.write(proc, b"x"),
        Err(lattice_wasm_runtime::ProcessError::InputFull),
        "case=queue-overflow"
    );
    host.abort_transaction();
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        host.begin_transaction(ProcessTransactionMode::Live);
        match host.write(proc, b"x") {
            Ok(()) => {
                host.commit_transaction().expect("drained input commit");
                break;
            }
            Err(lattice_wasm_runtime::ProcessError::InputFull) => {
                host.abort_transaction();
                assert!(Instant::now() < deadline, "case=input-drained");
                thread::sleep(Duration::from_millis(25));
            }
            Err(error) => panic!("unexpected write error: {error:?}"),
        }
    }
    host.begin_transaction(ProcessTransactionMode::Live);
    host.signal(proc, Signal::Kill).expect("signal kill");
    host.commit_transaction().expect("kill commit");
}

#[test]
fn close_of_missing_journal_is_a_noop_and_keeps_daemon_alive() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = "00000000000000000000000000000071";
    let journal = journal_from_iid(iid).expect("journal");
    let mut service = ProcService::connect(harness.daemon.socket.clone(), 4).expect("service");
    service
        .close_journal_async(iid.to_owned(), journal, CloseMode::Close)
        .expect("close worker");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut closed = None;
    while Instant::now() < deadline && closed.is_none() {
        while let Some(message) = service.try_recv() {
            if let ProcMessage::Closed { iid, ok } = message {
                closed = Some((iid, ok));
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        closed,
        Some((iid.to_owned(), true)),
        "case=missing-journal-noop"
    );
    assert!(service.ping(), "case=daemon-alive");
}

#[test]
fn daemon_lost_close_removes_failed_instance_and_prunes_placement() {
    let _serial = serial_daemon();
    let mut harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    harness.daemon.stop();
    wait_until(&mut world, "daemon-lost-failed", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Failed)
    });
    assert_eq!(
        world.close(&iid),
        InstanceCloseResponse::Ok,
        "case=close-ok"
    );
    wait_until(&mut world, "lost-close-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
}

#[test]
fn daemon_lost_kill_removes_failed_instance_and_prunes_placement() {
    let _serial = serial_daemon();
    let mut harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    harness.daemon.stop();
    wait_until(&mut world, "daemon-lost-failed", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Failed)
    });
    world
        .worker
        .runtime
        .kill_pane_instance(iid.as_str())
        .expect("kill requested");
    wait_until(&mut world, "lost-kill-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
}

#[test]
fn daemon_lost_reconcile_stop_removes_failed_instance_and_prunes_placement() {
    let _serial = serial_daemon();
    let mut harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    let _placement = attach_placement(&mut world, &iid);
    harness.daemon.stop();
    wait_until(&mut world, "daemon-lost-failed", |world| {
        world.worker.phase(&iid) == Some(InstancePhase::Failed)
    });
    world.worker.runtime.set_projects(BTreeSet::new());
    wait_until(&mut world, "lost-stop-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
}

#[test]
fn daemon_loss_during_close_finishes_closing_instance() {
    let _serial = serial_daemon();
    let mut harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    assert_eq!(
        paste(&mut world, &iid, "trap '' HUP; echo HUP_IGNORED\n"),
        Some(IntentResult::Ok)
    );
    wait_marker(&mut world, &iid, "HUP_IGNORED");
    let _placement = attach_placement(&mut world, &iid);
    assert_eq!(
        world.close(&iid),
        InstanceCloseResponse::Ok,
        "case=close-ok"
    );
    for _ in 0..50 {
        world.step();
    }
    assert!(world.worker.has_record(&iid), "case=still-closing");
    harness.daemon.stop();
    wait_until(&mut world, "closing-finished-local", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
}

#[test]
fn kill_upgrade_reuses_active_close_worker() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    assert_eq!(
        paste(&mut world, &iid, "trap '' HUP; echo HUP_IGNORED; true\n"),
        Some(IntentResult::Ok)
    );
    // The echo of the typed line must not match: only the output ends here.
    wait_journal_marker(&mut world, &harness, &iid, "HUP_IGNORED\r\n");
    let _placement = attach_placement(&mut world, &iid);
    assert_eq!(
        world.close(&iid),
        InstanceCloseResponse::Ok,
        "case=close-ok"
    );
    for _ in 0..50 {
        world.step();
    }
    assert!(world.worker.has_record(&iid), "case=close-waiting");
    world
        .worker
        .runtime
        .kill_pane_instance(iid.as_str())
        .expect("kill upgrade");
    wait_until(&mut world, "upgraded-kill-removed", |world| {
        !world.worker.has_record(&iid)
    });
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

#[test]
fn stalled_process_input_does_not_block_healthy_process_input() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let iid = "00000000000000000000000000000062";
    let stalled = spawn_template("stalled", "exec sleep 20");
    let healthy = spawn_template("healthy", "exec cat");
    let config = ProcHostConfig::try_new(
        harness.daemon.socket.clone(),
        iid.to_owned(),
        vec![healthy, stalled],
        harness.dir.path().to_string_lossy().into_owned(),
        "/bin/sh".to_owned(),
        None,
    )
    .expect("config");
    let mut host = DaemonProcessHost::new(config).expect("host");
    let size = Size::try_new(80, 24).expect("size");
    host.begin_transaction(ProcessTransactionMode::Live);
    let blocked = host.spawn("stalled", size).expect("spawn stalled");
    let live = host.spawn("healthy", size).expect("spawn healthy");
    host.commit_transaction().expect("spawn commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(blocked, &vec![b'a'; 65_536])
        .expect("stalled write");
    host.commit_transaction().expect("stalled commit");
    host.begin_transaction(ProcessTransactionMode::Live);
    host.write(live, b"HEALTHY_PROCESS_MARKER\n")
        .expect("healthy write");
    host.commit_transaction().expect("healthy commit");

    let journal = journal_from_iid(iid).expect("journal");
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let snapshot = read_recovery_snapshot(&harness.daemon.socket, journal)
            .expect("snapshot")
            .expect("journal present");
        let mut out = Vec::new();
        for entry in snapshot.entries() {
            if let EntrySnapshotKind::Output { bytes } = entry.kind() {
                out.extend_from_slice(bytes);
            }
        }
        if String::from_utf8_lossy(&out).contains("HEALTHY_PROCESS_MARKER") {
            break;
        }
        assert!(Instant::now() < deadline, "case=healthy-process-proceeds");
        thread::sleep(Duration::from_millis(20));
    }
    host.begin_transaction(ProcessTransactionMode::Live);
    host.signal(blocked, Signal::Kill).expect("kill stalled");
    host.signal(live, Signal::Kill).expect("kill healthy");
    host.commit_transaction().expect("cleanup commit");
}

#[test]
fn runner_trap_recovers_from_real_daemon_replay_preserving_shell() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let package = shell_trap_package();
    let app_id = "dev.lattice.shelltrap";
    let mut world = harness.world_for(&package, app_id, 1, lattice_sync_state::Registry::new);
    let iid = create_app(&mut world, app_id);
    wait_running(&mut world, &iid);
    let before = call_app_intent(
        &mut world,
        app_id,
        &iid,
        "write",
        b"printf PRE_TRAP_SHELL_OK; echo\n".to_vec(),
    );
    assert_eq!(before, Some(IntentResult::Ok), "case=pre-trap-write");
    wait_journal_marker(&mut world, &harness, &iid, "PRE_TRAP_SHELL_OK");
    let stream = instance_state_stream_name(&iid);
    let tip_before = world.worker.runtime.host().owner().tip(&stream);
    let incarnation_before = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("status")
        .incarnation;

    let trap = call_app_intent(&mut world, app_id, &iid, "boom", b"trap".to_vec());
    assert!(trap.is_none(), "case=trap-balloons");
    let status = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("status");
    assert_eq!(
        status.phase,
        InstancePhase::Running,
        "case=recovered-running"
    );
    assert_eq!(status.failure_count, 0, "case=failure-count-reset");
    assert!(status.has_live_runner, "case=live-runner");
    assert_eq!(status.incarnation, incarnation_before, "case=stream-kept");
    assert_eq!(
        world.worker.runtime.host().owner().tip(&stream),
        tip_before,
        "case=replayed-state-equal"
    );

    let after = call_app_intent(
        &mut world,
        app_id,
        &iid,
        "write",
        b"printf POST_TRAP_SHELL_OK; echo\n".to_vec(),
    );
    assert_eq!(after, Some(IntentResult::Ok), "case=post-trap-write");
    wait_journal_marker(&mut world, &harness, &iid, "POST_TRAP_SHELL_OK");
    assert_same_shell_process(&harness, &iid);
}

enum ProxyCmd {
    Disconnect(SyncSender<()>),
    Resume(SyncSender<()>),
    Stop,
}

struct ProxyPair {
    client: UnixStream,
    server: UnixStream,
    to_server: Vec<u8>,
    to_client: Vec<u8>,
}

/// Controllable Unix socket proxy forwarding to a surviving `latticed-proc`
/// socket so tests can force transient IPC disconnects.
struct SocketProxy {
    socket: PathBuf,
    cmds: Option<SyncSender<ProxyCmd>>,
    handle: Option<JoinHandle<()>>,
}

impl SocketProxy {
    fn start(socket: PathBuf, target: PathBuf) -> Self {
        drop(std::fs::remove_file(&socket));
        let listener = UnixListener::bind(&socket).expect("bind proxy socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking proxy listener");
        let (cmds_tx, cmds_rx) = sync_channel(8);
        let proxy_path = socket.clone();
        let handle = thread::spawn(move || run_proxy(proxy_path, target, listener, cmds_rx));
        Self {
            socket,
            cmds: Some(cmds_tx),
            handle: Some(handle),
        }
    }

    fn disconnect(&self) {
        let (ack_tx, ack_rx) = sync_channel(1);
        if let Some(cmds) = &self.cmds {
            cmds.send(ProxyCmd::Disconnect(ack_tx))
                .expect("send disconnect");
            ack_rx.recv().expect("disconnect ack");
        }
    }

    fn resume(&self) {
        let (ack_tx, ack_rx) = sync_channel(1);
        if let Some(cmds) = &self.cmds {
            cmds.send(ProxyCmd::Resume(ack_tx)).expect("send resume");
            ack_rx.recv().expect("resume ack");
        }
    }
}

impl Drop for SocketProxy {
    fn drop(&mut self) {
        if let Some(cmds) = self.cmds.take() {
            drop(cmds.send(ProxyCmd::Stop));
        }
        if let Some(handle) = self.handle.take() {
            drop(handle.join());
        }
        drop(std::fs::remove_file(&self.socket));
    }
}

fn run_proxy(socket: PathBuf, target: PathBuf, initial: UnixListener, cmds: Receiver<ProxyCmd>) {
    let mut listener = Some(initial);
    let mut pairs: Vec<ProxyPair> = Vec::new();
    loop {
        if !handle_proxy_cmds(&socket, &mut listener, &mut pairs, &cmds) {
            return;
        }
        if let Some(active) = listener.as_ref() {
            accept_proxy_pairs(active, &target, &mut pairs);
        }
        pairs.retain_mut(pump_pair);
        thread::sleep(Duration::from_millis(1));
    }
}

fn handle_proxy_cmds(
    socket: &Path,
    listener: &mut Option<UnixListener>,
    pairs: &mut Vec<ProxyPair>,
    cmds: &Receiver<ProxyCmd>,
) -> bool {
    loop {
        match cmds.try_recv() {
            Ok(ProxyCmd::Disconnect(ack)) => {
                *listener = None;
                drop(std::fs::remove_file(socket));
                shutdown_pairs(pairs);
                if ack.send(()).is_err() {}
            }
            Ok(ProxyCmd::Resume(ack)) => {
                drop(std::fs::remove_file(socket));
                let bound = UnixListener::bind(socket).expect("rebind proxy socket");
                bound.set_nonblocking(true).expect("nonblocking rebind");
                *listener = Some(bound);
                if ack.send(()).is_err() {}
            }
            Ok(ProxyCmd::Stop) | Err(TryRecvError::Disconnected) => {
                drop(listener.take());
                shutdown_pairs(pairs);
                return false;
            }
            Err(TryRecvError::Empty) => return true,
        }
    }
}

fn accept_proxy_pairs(active: &UnixListener, target: &Path, pairs: &mut Vec<ProxyPair>) {
    while let Ok((client, _)) = active.accept() {
        if let Ok(server) = UnixStream::connect(target)
            && client.set_nonblocking(true).is_ok()
            && server.set_nonblocking(true).is_ok()
        {
            pairs.push(ProxyPair {
                client,
                server,
                to_server: Vec::new(),
                to_client: Vec::new(),
            });
        }
    }
}

fn shutdown_pairs(pairs: &mut Vec<ProxyPair>) {
    for pair in pairs.drain(..) {
        drop(pair.client.shutdown(Shutdown::Both));
        drop(pair.server.shutdown(Shutdown::Both));
    }
}

fn pump_pair(pair: &mut ProxyPair) -> bool {
    let forward = pump_half(&mut pair.client, &mut pair.server, &mut pair.to_server);
    let backward = pump_half(&mut pair.server, &mut pair.client, &mut pair.to_client);
    forward && backward
}

fn pump_half(src: &mut UnixStream, dst: &mut UnixStream, pending: &mut Vec<u8>) -> bool {
    if !flush_pending(dst, pending) {
        return false;
    }
    let mut buf = [0_u8; 4096];
    loop {
        match src.read(&mut buf) {
            Ok(0) => return false,
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                if !flush_pending(dst, pending) {
                    return false;
                }
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
}

fn flush_pending(dst: &mut UnixStream, pending: &mut Vec<u8>) -> bool {
    while !pending.is_empty() {
        match dst.write(pending) {
            Ok(0) => return false,
            Ok(n) => {
                pending.drain(..n);
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => return true,
            Err(_) => return false,
        }
    }
    true
}

fn connect_proxied_world(harness: &Harness, proxy: &SocketProxy) -> World<FsStore> {
    let terminal = Package::decode(PACKAGE_BYTES).expect("terminal package");
    let demo = Package::decode(lattice_demo_package::PACKAGE_BYTES).expect("demo package");
    let mut runtime = harness.runtime_for(&terminal, APP_ID, SCHEMA_VERSION, terminal_registry);
    runtime.register_schema(
        lattice_demo_package::APP_ID,
        StateSchema {
            schema_version: lattice_demo_package::SCHEMA_VERSION,
            registry: lattice_demo_package::demo_registry,
        },
    );
    runtime
        .attach_proc_socket(proxy.socket.clone())
        .expect("attach proxy socket");
    let mut world = World::connect(runtime, &[terminal, demo]);
    world.until_provisioned(2);
    world
}

fn wait_during_disconnect(
    world: &mut World<FsStore>,
    harness: &Harness,
    iid: &InstanceId,
    demo_iid: &InstanceId,
) {
    let outage_start = Instant::now();
    let outage_deadline = outage_start + Duration::from_secs(10);
    loop {
        world.step();
        assert_eq!(
            world.worker.phase(iid),
            Some(InstancePhase::Running),
            "case=stays-running-while-reconnecting"
        );
        let ready = outage_start.elapsed() >= Duration::from_millis(80)
            && String::from_utf8_lossy(&journal_output(harness, iid)).contains("OUTAGE_OK");
        if ready {
            break;
        }
        assert!(
            Instant::now() < outage_deadline,
            "case=during-disconnect-output"
        );
        thread::sleep(Duration::from_millis(5));
    }

    // LD-29: non-process apps keep serving while reconnecting, and process
    // intents reset cleanly without marking the process instance failed.
    let demo_reply = world
        .intent(
            lattice_demo_package::APP_ID,
            demo_iid,
            lattice_demo_common::METHOD_INCREMENT,
        )
        .expect("demo intent answers while reconnecting");
    assert_eq!(
        decode_intent_result(&demo_reply),
        Ok(IntentResult::Ok),
        "case=non-process-app-serves-during-reconnect"
    );
    assert_eq!(
        paste(world, iid, "ignored"),
        None,
        "case=suspended-process-intent-resets"
    );
    assert_eq!(
        world.worker.phase(iid),
        Some(InstancePhase::Running),
        "case=still-running-after-intent-reset"
    );
}

fn wait_reconnected_and_verify_shell(
    world: &mut World<FsStore>,
    harness: &Harness,
    iid: &InstanceId,
    journal: lattice_proc_ipc::JournalId,
    incarnation_before: u64,
    pid_before: u32,
) {
    wait_until(world, "reconnected-journal-recovered", |world| {
        let live = world
            .worker
            .runtime
            .host()
            .instance_status(iid.as_str())
            .is_some_and(|status| status.phase == InstancePhase::Running && status.has_live_runner);
        live && terminal_text(world, iid)
            .is_some_and(|text| text.contains("BEFORE_DISCONNECT") && text.contains("OUTAGE_OK"))
    });
    assert_eq!(
        world
            .worker
            .runtime
            .host()
            .instance_status(iid.as_str())
            .expect("status")
            .incarnation,
        incarnation_before,
        "case=stream-incarnation-kept"
    );
    assert_eq!(
        paste(world, iid, "printf AFTER_RECONNECT; echo\n"),
        Some(IntentResult::Ok),
        "case=after-reconnect-paste"
    );
    wait_marker(world, iid, "AFTER_RECONNECT");
    assert_same_shell_process(harness, iid);
    let pid_after = read_recovery_snapshot(&harness.daemon.socket, journal)
        .expect("snapshot")
        .expect("journal")
        .processes()[0]
        .pid();
    assert_eq!(pid_after, pid_before, "case=same-shell-pid");
}

#[test]
fn transient_proc_disconnect_reconnects_with_backoff_and_recovers_surviving_journal() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let proxy = SocketProxy::start(
        harness.dir.path().join("run/proxy.sock"),
        harness.daemon.socket.clone(),
    );
    let mut world = connect_proxied_world(&harness, &proxy);

    let demo_iid = common::demo_iid();
    wait_until(&mut world, "demo-running", |world| {
        world.worker.phase(&demo_iid) == Some(InstancePhase::Running)
    });
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);

    assert_eq!(
        paste(&mut world, &iid, "printf BEFORE_DISCONNECT; echo\n"),
        Some(IntentResult::Ok),
        "case=before-disconnect-paste"
    );
    wait_marker(&mut world, &iid, "BEFORE_DISCONNECT");

    let journal = journal_from_iid(iid.as_str()).expect("journal");
    let pid_before = read_recovery_snapshot(&harness.daemon.socket, journal)
        .expect("snapshot")
        .expect("journal")
        .processes()[0]
        .pid();
    let incarnation_before = world
        .worker
        .runtime
        .host()
        .instance_status(iid.as_str())
        .expect("status")
        .incarnation;

    assert_eq!(
        paste(
            &mut world,
            &iid,
            "printf 'ARMED_%s\n' OK; (sleep 0.25; printf 'OUTAGE_%s\n' OK) &\n"
        ),
        Some(IntentResult::Ok),
        "case=schedule-during-disconnect-output"
    );
    wait_marker(&mut world, &iid, "ARMED_OK");
    proxy.disconnect();
    wait_during_disconnect(&mut world, &harness, &iid, &demo_iid);
    proxy.resume();
    wait_reconnected_and_verify_shell(
        &mut world,
        &harness,
        &iid,
        journal,
        incarnation_before,
        pid_before,
    );
}

/// Starts a shell that ignores `SIGHUP`, in a tab of its own, and returns
/// the instance, the tab id, and the shell's OS pid.
fn hup_ignoring_tab(world: &mut World<FsStore>, harness: &Harness) -> (InstanceId, String, u32) {
    let (iid, pid) = hup_ignoring_shell(world, harness);
    let (tab, _placement) = open_tab_with(world, &iid);
    (iid, tab, pid)
}

/// Starts a shell that ignores `SIGHUP` and returns the instance and the
/// shell's OS pid.
fn hup_ignoring_shell(world: &mut World<FsStore>, harness: &Harness) -> (InstanceId, u32) {
    let iid = create_terminal(world);
    wait_running(world, &iid);
    assert_eq!(
        paste(world, &iid, "trap '' HUP; echo IGNORES_HUP; sleep 600\n"),
        Some(IntentResult::Ok)
    );
    wait_journal_marker(world, harness, &iid, "IGNORES_HUP\r\n");
    let journal = journal_from_iid(iid.as_str()).expect("journal");
    let snapshot = read_recovery_snapshot(&harness.daemon.socket, journal)
        .expect("snapshot")
        .expect("journal");
    let pid = snapshot.processes().first().expect("process record").pid();
    assert!(os_process_alive(pid), "case=shell-started");
    (iid, pid)
}

fn os_process_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

/// Pumps the worker long enough for a `SIGHUP` close to take effect.
fn settle(world: &mut World<FsStore>) {
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until {
        world.step();
        thread::sleep(Duration::from_millis(5));
    }
}

fn call_tab_kill(world: &mut World<FsStore>, tab: String) -> TabKillResponse {
    let request = encode_canonical(&TabKillRequest { tab });
    let bytes = world.call(METHOD_TAB_KILL, request).expect("kill answer");
    decode_canonical(&bytes).expect("kill decode")
}

fn wait_gone(world: &mut World<FsStore>, iid: &InstanceId, pid: u32) {
    wait_until(world, "kill-removed", |world| {
        !world.worker.has_record(iid) && !os_process_alive(pid)
    });
}

// WSPC-48, PR-29: tab.close only hangs up, so a process ignoring SIGHUP runs on.
#[test]
#[cfg(target_os = "linux")]
fn wspc48_tab_close_leaves_a_sighup_ignoring_process_running() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let (iid, tab, pid) = hup_ignoring_tab(&mut world, &harness);
    let request = encode_canonical(&TabCloseRequest { tab });
    let bytes = world.call(METHOD_TAB_CLOSE, request).expect("close answer");
    assert_eq!(decode_canonical(&bytes), Ok(TabCloseResponse::Ok));
    settle(&mut world);
    assert!(os_process_alive(pid), "case=shell-survives-close");
    assert!(world.worker.has_record(&iid), "case=still-closing");
    world
        .worker
        .runtime
        .kill_pane_instance(iid.as_str())
        .expect("cleanup kill");
    wait_gone(&mut world, &iid, pid);
}

// WSPC-51, PR-31: tab.kill ends a process that ignores SIGHUP.
#[test]
#[cfg(target_os = "linux")]
fn wspc51_tab_kill_ends_a_sighup_ignoring_process() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let (iid, tab, pid) = hup_ignoring_tab(&mut world, &harness);
    assert_eq!(call_tab_kill(&mut world, tab), TabKillResponse::Ok);
    wait_gone(&mut world, &iid, pid);
    assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
    assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
}

// WSPC-51: tab.kill ends every instance placed in the tab.
#[test]
#[cfg(target_os = "linux")]
fn wspc51_tab_kill_ends_every_instance_in_the_tab() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let (first, tab, first_pid) = hup_ignoring_tab(&mut world, &harness);
    let (second, second_pid) = hup_ignoring_shell(&mut world, &harness);
    let _placement = attach_to_tab(&mut world, &tab, &second);
    let (third, third_pid) = hup_ignoring_shell(&mut world, &harness);
    let _placement = attach_to_tab(&mut world, &tab, &third);
    assert_eq!(call_tab_kill(&mut world, tab), TabKillResponse::Ok);
    for (iid, pid) in [(first, first_pid), (second, second_pid), (third, third_pid)] {
        wait_gone(&mut world, &iid, pid);
        assert!(!workspace_has_iid(&world, &iid), "case=placement-pruned");
        assert!(!journal_exists(&harness, &iid), "case=journal-dropped");
    }
}

// WSPC-51: tab.kill upgrades an instance already closing with SIGHUP.
#[test]
#[cfg(target_os = "linux")]
fn wspc51_tab_kill_upgrades_an_instance_already_closing() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let (iid, tab, pid) = hup_ignoring_tab(&mut world, &harness);
    assert_eq!(world.close(&iid), InstanceCloseResponse::Ok, "case=close");
    settle(&mut world);
    assert!(os_process_alive(pid), "case=shell-survives-close");
    assert_eq!(call_tab_kill(&mut world, tab), TabKillResponse::Ok);
    wait_gone(&mut world, &iid, pid);
}

/// TE-28: a program that floods queries and never reads its input fills the
/// PTY input queue; the dropped replies must not fail the instance.
#[test]
fn a_full_input_queue_drops_query_replies_and_keeps_the_terminal() {
    let _serial = serial_daemon();
    let harness = Harness::new();
    let mut world = harness.world();
    let iid = create_terminal(&mut world);
    wait_running(&mut world, &iid);
    attach_placement(&mut world, &iid);
    // 30 batches of 700 `OSC 10` queries owe far more than 64 KiB of replies.
    let flood = "stty raw -echo; q=$(printf '\\033]10;?\\007'); b=; i=0; \
                 while [ $i -lt 700 ]; do b=$b$q; i=$((i+1)); done; n=0; \
                 while [ $n -lt 30 ]; do printf %s. \"$b\"; sleep 0.05; n=$((n+1)); done; \
                 printf 'FLOOD_%s' DONE; sleep 100\n";
    assert_eq!(
        paste(&mut world, &iid, flood),
        Some(IntentResult::Ok),
        "case=paste-ok"
    );
    wait_until(&mut world, "flood-finished", |world| {
        assert_ne!(
            world.worker.phase(&iid),
            Some(InstancePhase::Failed),
            "case=instance-survives"
        );
        terminal_text(world, &iid).is_some_and(|text| text.contains("FLOOD_DONE"))
    });
    // PR-input-reserve: replies leave room for what the user types.
    for (name, ctrl) in [("a", false), ("c", true), ("b", false)] {
        let name = KeyName::Character(name.to_owned());
        let key = TermKeyRequest::new(name, KeyAction::Press, false, ctrl, false, false);
        assert_eq!(
            probe(&mut world, &iid, "key", key.encode()),
            Some(IntentResult::Ok),
            "case=ctrl-{ctrl}"
        );
    }
    let typed = "typed ".repeat(1_000);
    assert_eq!(
        paste(&mut world, &iid, &typed),
        Some(IntentResult::Ok),
        "case=paste-after-flood"
    );
}
