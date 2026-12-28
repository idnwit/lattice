//! Deck structured event tests: lifecycle decisions log stable codes, and
//! payload text, key bytes, RPC payloads, and state values never reach the
//! log file (LG-14, LG-16, LG-22).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::sync_channel;

use gpui::{Entity, TestAppContext};
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    AddWorkerFrame, AppPickerEntry, AppPickerFrame, AppPickerTarget, ChromeInput, LinkState,
    ShellFrame, ShellInput,
};
use lattice_link_contract::NodeId;
use lattice_pairing::{Config, Role, save_config};
use lattice_reliable_contract::{CloseReason, ReliableConn};
use lattice_reliable_memory::MemoryConn;
use lattice_rpc::RpcConn;
use lattice_sync_state::{Node, ObjectNode};
use lattice_workspace::{InstanceError, SessionCreateResponse, WorkspaceError};
use serde_json::Value;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Registry, filter::LevelFilter, fmt};

use super::app_picker::{InstancePlan, PickerPlans, spawn_scripted as spawn_picker_scripted};
use super::sessions::{Plan, projects_node, spawn_scripted};
use super::{
    DIAL_LOG_LEN, MAX_ROUNDS, ROUND_SLEEP, TestIo, dialog_error, direct_status, peer, pinned,
    redial_uplink, signaled_uplink, test_host, worker_payload, zero_pin_deck_dir,
};
use crate::host::{self, DeckHost};
use crate::io::DeckIo as _;
use crate::startup;
use crate::uplink::{DialFailure, DialFuture, Uplink};

/// Process-wide capture directory; each test thread writes its own file.
fn capture_dir() -> PathBuf {
    std::env::temp_dir().join(format!("lattice-deck-log-tests-{}", std::process::id()))
}

fn thread_capture_path(dir: &Path) -> PathBuf {
    let raw = format!("{:?}", std::thread::current().id());
    let id: String = raw
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect();
    dir.join(format!("{id}.jsonl"))
}

/// Routes one thread's events to its append-only capture file when it exists.
struct ThreadFileWriter {
    dir: PathBuf,
}

enum ThreadWriter {
    File(File),
    Discard(io::Sink),
}

impl io::Write for ThreadWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::File(file) => file.write(buf),
            Self::Discard(sink) => sink.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::File(file) => file.flush(),
            Self::Discard(sink) => sink.flush(),
        }
    }
}

impl<'a> MakeWriter<'a> for ThreadFileWriter {
    type Writer = ThreadWriter;

    fn make_writer(&'a self) -> Self::Writer {
        let path = thread_capture_path(&self.dir);
        // No capture file on this thread means another test owns it; drop the event.
        match OpenOptions::new().append(true).open(&path) {
            Ok(file) => ThreadWriter::File(file),
            Err(_) => ThreadWriter::Discard(io::sink()),
        }
    }
}

/// Owns the single process-wide capture subscriber and its temporary directory.
struct LogCapture {
    dir: PathBuf,
}

impl LogCapture {
    /// Installs the one process-wide capture subscriber for this test binary.
    /// It routes events to per-thread files, so parallel tests never share a
    /// writer. A pre-existing global subscriber is a test setup failure.
    fn install() -> Self {
        let dir = capture_dir();
        fs::create_dir_all(&dir).expect("capture directory");
        let layer = fmt::layer()
            .json()
            .with_current_span(false)
            .with_span_list(false)
            .with_writer(ThreadFileWriter { dir: dir.clone() });
        let subscriber = Registry::default()
            .with(layer)
            .with(LevelFilter::from_level(tracing::Level::INFO));
        let dispatch = tracing::Dispatch::new(subscriber);
        tracing::dispatcher::set_global_default(dispatch)
            .expect("capture installs the only global tracing subscriber in this test binary");
        Self { dir }
    }

    /// Captures the JSON events emitted on the calling thread while `body`
    /// runs. Events from other threads are not merged: each thread has its own
    /// append-only file, so parallel tests stay isolated. Deck events run on
    /// the calling thread under the GPUI test scheduler.
    fn capture<T>(&self, body: impl FnOnce() -> T) -> (T, Vec<Value>, Vec<u8>) {
        let path = thread_capture_path(&self.dir);
        fs::write(&path, b"").expect("reset thread capture file");
        let value = body();
        let bytes = fs::read(&path).expect("capture readable");
        fs::remove_file(&path).expect("remove capture file");
        let events = String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| serde_json::from_str(line).expect("capture line is JSON"))
            .collect();
        (value, events, bytes)
    }
}

impl Drop for LogCapture {
    fn drop(&mut self) {
        if fs::remove_dir_all(&self.dir).is_err() {
            // Best-effort test cleanup; a missing directory is already clean.
        }
    }
}

fn find<'a>(events: &'a [Value], message: &str) -> &'a Value {
    events
        .iter()
        .find(|event| event["fields"]["message"] == message)
        .unwrap_or_else(|| panic!("missing event {message}: {events:?}"))
}

fn find_all<'a>(events: &'a [Value], message: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter(|event| event["fields"]["message"] == message)
        .collect()
}

fn assert_secret_absent(bytes: &[u8], secret: &str) {
    let text = String::from_utf8_lossy(bytes);
    assert!(!text.contains(secret), "case=secret-logged secret={secret}");
}

fn assert_key_absent(bytes: &[u8], data_dir: &Path) {
    let key = fs::read(data_dir.join(lattice_pairing::IDENTITY_KEY_FILE)).expect("identity key");
    assert_eq!(key.len(), 32, "case=key-len");
    assert!(
        !bytes
            .windows(key.len())
            .any(|window| window == key.as_slice()),
        "case=raw-key-logged"
    );
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = String::from_utf8_lossy(bytes);
    assert!(!text.contains(&hex), "case=hex-key-logged");
}

/// LG-16: synchronized state values and RPC payload text stay out of logs.
fn assert_no_rpc_or_state_values(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    let markers = [
        "Count: 0",
        "Count: 1",
        lattice_demo_package::CANONICAL_PACKAGE_ID,
    ];
    for marker in markers {
        assert!(
            !text.contains(marker),
            "case=payload-logged marker={marker}"
        );
    }
}

fn open_add_worker<C>(app: &TestAppContext, host: &Entity<DeckHost<C>>)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    app.update(|cx| {
        let (delivery, _) = host.update(cx, |host, cx| {
            host.main_input(ShellInput::Chrome(ChromeInput::OpenAddWorker), cx)
        });
        assert_eq!(delivery, Delivery::Accepted, "case=open-dialog");
    });
}

fn submit_light<C>(
    app: &TestAppContext,
    host: &Entity<DeckHost<C>>,
    payload: &str,
) -> (Delivery, ShellFrame)
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    app.update(|cx| {
        host.update(cx, |host, cx| {
            host.main_input(
                ShellInput::Chrome(ChromeInput::SubmitAddWorkerPayload {
                    payload: payload.to_owned(),
                }),
                cx,
            )
        })
    })
}

fn shown_light<C>(app: &TestAppContext, host: &Entity<DeckHost<C>>) -> ShellFrame
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    app.run_until_parked();
    app.update(|cx| host.read_with(cx, |host, _| host.shown()))
}

fn wait_host<C>(
    case: &str,
    app: &TestAppContext,
    host: &Entity<DeckHost<C>>,
    mut done: impl FnMut(&DeckHost<C>) -> bool,
) where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    for _ in 0..MAX_ROUNDS {
        app.run_until_parked();
        let bound = app.update(|cx| host.read_with(cx, |host, _| done(host)));
        if bound {
            return;
        }
        std::thread::sleep(ROUND_SLEEP);
    }
    panic!("case={case} timed out waiting for host state");
}

fn wait_frame<C>(
    case: &str,
    app: &TestAppContext,
    host: &Entity<DeckHost<C>>,
    mut done: impl FnMut(&ShellFrame) -> bool,
) -> ShellFrame
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    for _ in 0..MAX_ROUNDS {
        let frame = shown_light(app, host);
        if done(&frame) {
            return frame;
        }
        std::thread::sleep(ROUND_SLEEP);
    }
    let frame = shown_light(app, host);
    panic!("case={case} timed out: link={:?}", frame.title_bar().link());
}

fn check_startup_events(log: &LogCapture) {
    let dir = tempfile::tempdir().expect("temp dir");
    let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
    save_config(dir.path(), &config).expect("save config");
    let bind: SocketAddr = "127.0.0.1:0".parse().expect("bind");
    let (started, events, bytes) = log.capture(|| {
        let mut started =
            startup::start(dir.path().to_path_buf(), bind, None).expect("deck starts");
        started.io.shut_down();
        started
    });
    drop(started);
    let loaded = find(&events, "deck config loaded");
    assert_eq!(loaded["level"], "INFO", "case=config-level");
    assert_eq!(loaded["fields"]["peers"], 0, "case=config-peers");
    let node = find(&events, "deck node started");
    assert_eq!(node["level"], "INFO", "case=node-level");
    assert_eq!(node["fields"]["workers"], 0, "case=node-workers");
    let shutdown = find(&events, "deck node shut down");
    assert_eq!(shutdown["level"], "INFO", "case=shutdown-level");
    assert_key_absent(&bytes, dir.path());
}

fn check_add_worker_events(log: &LogCapture) {
    let (dir, config, local) = zero_pin_deck_dir();
    let (worker_peer, payload, _) = worker_payload(61, "PAYLOAD_NAME_SECRET_MARKER", 9100);
    let invalid = "{\"version\":1,\"peer_id\":\"INVALID_PAYLOAD_SECRET_MARKER\"}";
    let (deck_conn, _worker_side) =
        lattice_reliable_memory::conn_pair(local, worker_peer).expect("memory pair");
    let (dialed_tx, _dialed_rx) = sync_channel(DIAL_LOG_LEN);
    let uplink = signaled_uplink(worker_peer, RpcConn::new(deck_conn), dialed_tx);
    let (io, _live_pins, _shutdowns) = TestIo::persistent(local, dir.path(), config, vec![uplink]);
    let app = TestAppContext::single();
    let host = app.update(|cx| host::start(test_host(io, Vec::new(), None), cx));
    open_add_worker(&app, &host);
    let (_, events, bytes) = log.capture(|| {
        let (_, frame) = submit_light(&app, &host, invalid);
        assert_eq!(dialog_error(&frame), Some("pair.json"), "case=invalid");
        let (_, frame) = submit_light(&app, &host, &payload);
        let connecting =
            matches!(frame.add_worker(), AddWorkerFrame::Dialog(dialog) if dialog.connecting());
        assert!(connecting, "case=connecting");
    });
    let rejected = find(&events, "add-worker payload rejected");
    assert_eq!(rejected["level"], "WARN", "case=reject-level");
    assert_eq!(rejected["fields"]["code"], "pair.json", "case=reject-code");
    let pinned = find(&events, "add-worker pending");
    assert_eq!(pinned["level"], "INFO", "case=pin-level");
    assert_eq!(
        pinned["fields"]["peer"],
        worker_peer.to_hex(),
        "case=pin-peer"
    );
    assert_eq!(pinned["fields"]["is_new"], true, "case=pin-new");
    assert_secret_absent(&bytes, "PAYLOAD_NAME_SECRET_MARKER");
    assert_secret_absent(&bytes, &payload);
    assert_secret_absent(&bytes, "INVALID_PAYLOAD_SECRET_MARKER");
    assert_key_absent(&bytes, dir.path());
}

fn check_live_pin_rejection_events(log: &LogCapture) {
    let (dir, config, local) = zero_pin_deck_dir();
    let (_worker_peer, payload, _) = worker_payload(62, "REJECTED_PAYLOAD_SECRET", 9110);
    let (io, _live_pins, _shutdowns) = TestIo::persistent(local, dir.path(), config, Vec::new());
    let app = TestAppContext::single();
    let host = app.update(|cx| {
        host::start(
            test_host(
                io.failing_live_pin(lattice_node::LivePinError::Closed),
                Vec::new(),
                None,
            ),
            cx,
        )
    });
    open_add_worker(&app, &host);
    let (_, events, bytes) = log.capture(|| {
        let (_, frame) = submit_light(&app, &host, &payload);
        assert_eq!(dialog_error(&frame), Some("node.closed"), "case=closed");
    });
    let rejected = find(&events, "add-worker pin refused");
    assert_eq!(rejected["level"], "WARN", "case=level");
    assert_eq!(rejected["fields"]["code"], "node.closed", "case=code");
    assert_secret_absent(&bytes, "REJECTED_PAYLOAD_SECRET");
    assert_secret_absent(&bytes, &payload);
}

fn check_worker_connection_events(log: &LogCapture) {
    let peer_a = peer(71);
    let (deck_first, worker_first) =
        lattice_reliable_memory::conn_pair(peer(1), peer_a).expect("first pair");
    let (deck_second, _worker_second) =
        lattice_reliable_memory::conn_pair(peer(1), peer_a).expect("second pair");
    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
    let uplink = redial_uplink(
        peer_a,
        RpcConn::new(deck_first),
        RpcConn::new(deck_second),
        gate_rx,
    );
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(peer_a, "alpha")], None);
    let ((), events, _) = log.capture(|| {
        let app = TestAppContext::single();
        let host = app.update(|cx| host::start(deck, cx));
        wait_host("bound", &app, &host, |host| host.is_bound());
        worker_first.close(CloseReason::Done);
        wait_frame("offline", &app, &host, |frame| {
            matches!(
                frame.title_bar().link(),
                Some(LinkState::Offline {
                    code: "reliable.closed"
                })
            )
        });
        gate_tx.send(()).expect("redial gate");
        wait_frame("rebound", &app, &host, |frame| {
            matches!(frame.title_bar().link(), Some(LinkState::Connected { .. }))
        });
    });
    let bound = find_all(&events, "worker session bound");
    assert_eq!(bound.len(), 2, "case=two-binds");
    assert_eq!(bound[0]["fields"]["peer"], peer_a.to_hex(), "case=peer-0");
    assert_eq!(bound[0]["fields"]["rebound"], false, "case=new");
    assert_eq!(bound[1]["fields"]["rebound"], true, "case=rebound");
    let closed = find(&events, "worker connection closed");
    assert_eq!(
        closed["fields"]["code"], "reliable.closed",
        "case=close-code"
    );
}

fn check_dial_failure_events(log: &LogCapture) {
    let peer_a = peer(72);
    let uplink = failing_dial_uplink(peer_a, DialFailure::Final("reliable.auth"));
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(peer_a, "alpha")], None);
    let ((), events, _) = log.capture(|| {
        let app = TestAppContext::single();
        let host = app.update(|cx| host::start(deck, cx));
        wait_frame("final-failure", &app, &host, |frame| {
            matches!(
                frame.title_bar().link(),
                Some(LinkState::Offline {
                    code: "reliable.auth"
                })
            )
        });
    });
    let failed = find(&events, "worker connection failed");
    assert_eq!(failed["level"], "ERROR", "case=final-level");
    assert_eq!(failed["fields"]["code"], "reliable.auth", "case=final-code");
    assert_eq!(failed["fields"]["peer"], peer_a.to_hex(), "case=peer");
}

fn failing_dial_uplink(peer: NodeId, failure: DialFailure) -> Uplink<MemoryConn> {
    let mut once = Some(failure);
    Uplink {
        peer,
        dial: Box::new(move || -> DialFuture<MemoryConn> {
            match once.take() {
                Some(failure) => Box::pin(async move { Err(failure) }),
                None => Box::pin(std::future::pending()),
            }
        }),
        status: direct_status(peer),
    }
}

fn check_quit_events(log: &LogCapture) {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let deck = test_host(io, Vec::new(), None);
    let ((), events, _) = log.capture(|| {
        let app = TestAppContext::single();
        let _host = app.update(|cx| host::start(deck, cx));
        app.quit();
    });
    let stopping = find(&events, "deck stopping");
    assert_eq!(stopping["level"], "INFO", "case=stopping-level");
}

fn check_window_failure_events(log: &LogCapture) {
    let ((), events, _) =
        log.capture(super::windows::content_comes_back_when_its_window_cannot_open);
    let failed = find(&events, "detached window did not open");
    assert_eq!(failed["level"], "ERROR", "case=window-level");
    assert_eq!(failed["fields"]["code"], "deck.window", "case=window-code");
    let detail = failed["fields"]["detail"].as_str().expect("detail");
    assert!(detail.contains("no display"), "case=window-detail {detail}");
}

/// Secret project id/name/folder markers used to prove DK-24 redaction.
const SECRET_PROJECT: &str = "deadbeefdeadbeefdeadbeefdeadbeef";

fn assert_session_create_log(
    events: &[Value],
    bytes: &[u8],
    case: &str,
    message: &str,
    code: &str,
    worker: &str,
) {
    let submitted = find(events, "session create submitted");
    assert_eq!(submitted["level"], "INFO", "case={case}:submitted-level");
    let failed = find(events, message);
    assert_eq!(failed["level"], "WARN", "case={case}:level");
    assert_eq!(failed["fields"]["code"], code, "case={case}:code");
    assert_eq!(failed["fields"]["worker"], worker, "case={case}:worker");
    assert_secret_absent(bytes, SECRET_PROJECT);
    assert_secret_absent(bytes, "Secret Project");
    assert_secret_absent(bytes, "/work/secret-secret");
    assert_secret_absent(bytes, "Untitled");
}

fn check_session_create_case(log: &LogCapture, case: &str, plan: Plan, message: &str, code: &str) {
    let (rpc, _request_log) = spawn_scripted(plan);
    let worker_peer = peer(73);
    let uplink = super::memory_uplink_for(worker_peer, rpc);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(worker_peer, "alpha")], None);
    let app = TestAppContext::single();
    let host = app.update(|cx| host::start(deck, cx));
    wait_host("bound", &app, &host, |host| host.is_bound());
    let worker = super::worker_of(worker_peer);
    app.update(|cx| {
        host.update(cx, |host, _| {
            host.test_ingest_projects(
                &worker,
                &projects_node(&[(SECRET_PROJECT, "Secret Project", "/work/secret-secret", 1.0)]),
            );
        });
    });
    let (_, events, bytes) = log.capture(|| {
        let (delivery, _) = app.update(|cx| {
            host.update(cx, |host, cx| {
                host.main_input(
                    ShellInput::Chrome(ChromeInput::SubmitSessionCreate {
                        worker: worker.clone(),
                        project: SECRET_PROJECT.to_owned(),
                    }),
                    cx,
                )
            })
        });
        assert_eq!(delivery, Delivery::Accepted, "case={case}:accepted");
        wait_frame(case, &app, &host, |frame| {
            frame.session_create(SECRET_PROJECT).code().is_some()
        });
    });
    assert_session_create_log(&events, &bytes, case, message, code, worker.as_str());
}

fn secret_object(type_name: &str, fields: &[(&str, Node)]) -> Node {
    Node::Object(ObjectNode {
        type_name: type_name.to_owned(),
        fields: fields
            .iter()
            .map(|(name, node)| ((*name).to_owned(), node.clone()))
            .collect(),
    })
}

const SECRET_SESSION: &str = "secret-session-marker";
const SECRET_TAB: &str = "secret-tab-marker";
const SECRET_APP: &str = "dev.lattice.secret";

fn secret_workspace() -> Node {
    let tab = secret_object(
        "tab",
        &[
            ("id", Node::string(SECRET_TAB)),
            ("title", Node::string("Secret Tab Title")),
            ("placements", Node::List(Vec::new())),
        ],
    );
    let session = secret_object(
        "session",
        &[
            ("id", Node::string(SECRET_SESSION)),
            ("project", Node::string(SECRET_PROJECT)),
            ("title", Node::string("Secret Session Title")),
            ("tabs", Node::List(vec![tab])),
        ],
    );
    secret_object("workspace", &[("sessions", Node::List(vec![session]))])
}

fn assert_app_picker_log(events: &[Value], bytes: &[u8], worker: &lattice_deck_model::WorkerId) {
    let submitted = find(events, "app picker create submitted");
    assert_eq!(submitted["level"], "INFO", "case=submitted-level");
    assert_eq!(
        submitted["fields"]["worker"],
        worker.as_str(),
        "case=submitted-worker"
    );
    let failed = find(events, "app picker create failed");
    assert_eq!(failed["level"], "WARN", "case=failed-level");
    assert_eq!(
        failed["fields"]["worker"],
        worker.as_str(),
        "case=failed-worker"
    );
    assert_eq!(
        failed["fields"]["code"], "app.unknown_app",
        "case=failed-code"
    );
    for marker in [
        SECRET_PROJECT,
        "Secret Project",
        "/work/secret-secret",
        SECRET_SESSION,
        "Secret Session Title",
        SECRET_TAB,
        "Secret Tab Title",
        SECRET_APP,
        "Secret App Name",
    ] {
        assert_secret_absent(bytes, marker);
    }
}

fn check_app_picker_events(log: &LogCapture) {
    let plans = PickerPlans {
        instance: InstancePlan::Error(InstanceError::UnknownApp),
        ..PickerPlans::all_ok()
    };
    let (rpc, _calls) = spawn_picker_scripted(plans);
    let worker_peer = peer(74);
    let uplink = super::memory_uplink_for(worker_peer, rpc);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(worker_peer, "alpha")], None);
    let app = TestAppContext::single();
    let host = app.update(|cx| host::start(deck, cx));
    wait_host("bound", &app, &host, |host| host.is_bound());
    let worker = super::worker_of(worker_peer);
    app.update(|cx| {
        host.update(cx, |host, _| {
            host.test_set_picker_entries(vec![AppPickerEntry::new(SECRET_APP, "Secret App Name")]);
            host.test_ingest_projects(
                &worker,
                &projects_node(&[(SECRET_PROJECT, "Secret Project", "/work/secret-secret", 1.0)]),
            );
            host.test_ingest_workspace(&worker, &secret_workspace());
        });
    });
    let (_, events, bytes) = log.capture(|| {
        let (delivery, _) = app.update(|cx| {
            host.update(cx, |host, cx| {
                host.main_input(
                    ShellInput::Chrome(ChromeInput::OpenAppPicker(AppPickerTarget::existing_tab(
                        SECRET_TAB,
                    ))),
                    cx,
                )
            })
        });
        assert_eq!(delivery, Delivery::Accepted, "case=picker-open");
        let (delivery, _) = app.update(|cx| {
            host.update(cx, |host, cx| {
                host.main_input(
                    ShellInput::Chrome(ChromeInput::SubmitAppPickerEntry {
                        app: SECRET_APP.to_owned(),
                    }),
                    cx,
                )
            })
        });
        assert_eq!(delivery, Delivery::Accepted, "case=picker-submit");
        wait_frame("picker-error", &app, &host, |frame| {
            matches!(
                frame.app_picker(),
                AppPickerFrame::Open(dialog) if dialog.error() == Some("app.unknown_app")
            )
        });
    });
    assert_app_picker_log(&events, &bytes, &worker);
}

fn check_session_create_events(log: &LogCapture) {
    check_session_create_case(
        log,
        "rejected",
        Plan::Respond(SessionCreateResponse::Error(WorkspaceError::UnknownProject)),
        "session create rejected",
        "session.unknown_project",
    );
    check_session_create_case(
        log,
        "unknown",
        Plan::Reset,
        "session create outcome unknown",
        "session.outcome_unknown",
    );
}

fn check_no_payload_or_state_values(log: &LogCapture) {
    let worker = NodeId::from_bytes(crate::demo_worker::WORKER_NODE);
    let rpc = crate::demo_worker::connect().expect("demo worker starts");
    let uplink = super::memory_uplink_for(worker, rpc);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(worker, "demo-worker")], None);
    let ((), events, bytes) = log.capture(|| {
        let app = TestAppContext::single();
        let host = app.update(|cx| host::start(deck, cx));
        wait_frame("count-0", &app, &host, |frame| {
            super::shown_count(frame).as_deref() == Some("Count: 0")
        });
    });
    assert!(
        events
            .iter()
            .any(|event| event["fields"]["message"] == "worker session bound"),
        "case=captured-events"
    );
    assert_no_rpc_or_state_values(&bytes);
}

#[test]
fn deck_logging_events_codes_and_redaction() {
    let dir = capture_dir();
    {
        let log = LogCapture::install();
        check_startup_events(&log);
        check_add_worker_events(&log);
        check_live_pin_rejection_events(&log);
        check_worker_connection_events(&log);
        check_dial_failure_events(&log);
        check_quit_events(&log);
        check_window_failure_events(&log);
        check_session_create_events(&log);
        check_app_picker_events(&log);
        check_no_payload_or_state_values(&log);
    }
    assert!(!dir.exists(), "case=capture-dir-removed");
}
