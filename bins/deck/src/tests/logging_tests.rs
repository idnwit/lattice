//! Deck structured event tests: lifecycle decisions log stable codes, and
//! payload text and identity key bytes never reach the log file (LG-14,
//! LG-16, LG-22).

use std::fs::{self, File, OpenOptions};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::mpsc::sync_channel;

use lattice_deck_model::{AddWorkerFrame, LinkState};
use lattice_link_contract::NodeId;
use lattice_pairing::{Config, Role, save_config};
use lattice_reliable_contract::CloseReason;
use lattice_reliable_memory::MemoryConn;
use lattice_rpc::RpcConn;
use serde_json::Value;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{Registry, filter::LevelFilter, fmt};

use super::{
    DIAL_LOG_LEN, TestIo, counts, dialog_error, direct_status, offline, open, open_dialog, peer,
    pinned, placement, redial_uplink, shown, signaled_uplink, submit_payload, test_host, wait,
    worker_payload, zero_pin_deck_dir,
};
use crate::io::DeckIo as _;
use crate::startup;
use crate::uplink::{DialFailure, DialFuture, Uplink};

/// Writes each formatted event to an append-mode file without any lock.
struct FileSink(File);

impl<'a> MakeWriter<'a> for FileSink {
    type Writer = &'a File;

    fn make_writer(&'a self) -> Self::Writer {
        &self.0
    }
}

/// Runs `body` with a JSON-line INFO subscriber bound to the calling thread.
fn capture<T>(dir: &Path, body: impl FnOnce() -> T) -> (T, Vec<Value>, Vec<u8>) {
    let path = dir.join("events.jsonl");
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
        .expect("capture file");
    let layer = fmt::layer()
        .json()
        .with_current_span(false)
        .with_span_list(false)
        .with_writer(FileSink(file));
    let subscriber = Registry::default()
        .with(layer)
        .with(LevelFilter::from_level(tracing::Level::INFO));
    let dispatch = tracing::Dispatch::new(subscriber);
    let value = tracing::dispatcher::with_default(&dispatch, body);
    let bytes = fs::read(&path).expect("capture readable");
    let events = String::from_utf8_lossy(&bytes)
        .lines()
        .map(|line| serde_json::from_str(line).expect("capture line is JSON"))
        .collect();
    (value, events, bytes)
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

#[test]
fn startup_logs_config_and_node_without_key_material() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
    save_config(dir.path(), &config).expect("save config");
    let bind: SocketAddr = "127.0.0.1:0".parse().expect("bind");
    let (started, events, bytes) = capture(dir.path(), || {
        let mut started =
            startup::start(dir.path().to_path_buf(), bind, None, None).expect("deck starts");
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

#[test]
fn add_worker_logs_codes_without_payload_text_or_keys() {
    let (dir, config, local) = zero_pin_deck_dir();
    let (worker_peer, payload, _) = worker_payload(61, "PAYLOAD_NAME_SECRET_MARKER", 9100);
    let invalid = "{\"version\":1,\"peer_id\":\"INVALID_PAYLOAD_SECRET_MARKER\"}";
    let (deck_conn, _worker_side) =
        lattice_reliable_memory::conn_pair(local, worker_peer).expect("memory pair");
    let (dialed_tx, _dialed_rx) = sync_channel(DIAL_LOG_LEN);
    let uplink = signaled_uplink(worker_peer, RpcConn::new(deck_conn), dialed_tx);
    let (io, _live_pins, _shutdowns) = TestIo::persistent(local, dir.path(), config, vec![uplink]);
    let (host, mut cx) = open(test_host(io, Vec::new(), None));
    open_dialog(&host, &mut cx);
    let (_, events, bytes) = capture(dir.path(), || {
        let (_, frame) = submit_payload(&host, &mut cx, invalid);
        assert_eq!(dialog_error(&frame), Some("pair.json"), "case=invalid");
        let (_, frame) = submit_payload(&host, &mut cx, &payload);
        assert!(matches!(frame.add_worker(), AddWorkerFrame::Result(_)));
    });
    let rejected = find(&events, "add-worker payload rejected");
    assert_eq!(rejected["level"], "WARN", "case=reject-level");
    assert_eq!(rejected["fields"]["code"], "pair.json", "case=reject-code");
    let pinned = find(&events, "add-worker pinned");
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

#[test]
fn live_pin_rejection_logs_code_only_without_payload() {
    let (dir, config, local) = zero_pin_deck_dir();
    let (_worker_peer, payload, _) = worker_payload(62, "REJECTED_PAYLOAD_SECRET", 9110);
    let (io, _live_pins, _shutdowns) = TestIo::persistent(local, dir.path(), config, Vec::new());
    let (host, mut cx) = open(test_host(
        io.failing_live_pin(lattice_node::LivePinError::Closed),
        Vec::new(),
        None,
    ));
    open_dialog(&host, &mut cx);
    let (_, events, bytes) = capture(dir.path(), || {
        let (_, frame) = submit_payload(&host, &mut cx, &payload);
        assert_eq!(dialog_error(&frame), Some("node.closed"), "case=closed");
    });
    let rejected = find(&events, "add-worker live pin rejected");
    assert_eq!(rejected["level"], "WARN", "case=level");
    assert_eq!(rejected["fields"]["code"], "node.closed", "case=code");
    assert_eq!(
        rejected["fields"]["rejection"], "node.closed",
        "case=rejection"
    );
    assert_eq!(rejected["fields"]["restored"], true, "case=restored");
    assert_secret_absent(&bytes, "REJECTED_PAYLOAD_SECRET");
    assert_secret_absent(&bytes, &payload);
}

#[test]
fn worker_connection_logs_bind_rebind_and_close_codes() {
    let peer_a = peer(71);
    let first = crate::demo_worker::connect().expect("first worker");
    let probe = RpcConn::new(first.conn().clone());
    let second = crate::demo_worker::connect().expect("second worker");
    let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
    let uplink = redial_uplink(peer_a, first, second, gate_rx);
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(peer_a, "alpha")], None);
    let dir = tempfile::tempdir().expect("capture dir");
    let (_, events, _) = capture(dir.path(), || {
        let (host, mut cx) = open(deck);
        wait("bound", || shown(&host, &mut cx), counts("Count: 0"));
        probe.close(CloseReason::Done);
        wait("offline", || shown(&host, &mut cx), offline);
        gate_tx.send(()).expect("redial gate");
        wait(
            "rebound",
            || shown(&host, &mut cx),
            |frame| matches!(placement(frame).link(), LinkState::Connected { .. }),
        );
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

#[test]
fn worker_dial_failures_log_their_reliable_codes() {
    let peer_a = peer(72);
    let uplink = failing_dial_uplink(peer_a, DialFailure::Final("reliable.auth"));
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), vec![uplink]);
    let deck = test_host(io, vec![pinned(peer_a, "alpha")], None);
    let dir = tempfile::tempdir().expect("capture dir");
    let (_, events, _) = capture(dir.path(), || {
        let (host, mut cx) = open(deck);
        wait(
            "final-failure",
            || shown(&host, &mut cx),
            |frame| {
                matches!(
                    frame.title_bar().link(),
                    Some(LinkState::Offline {
                        code: "reliable.auth"
                    })
                )
            },
        );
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

#[test]
fn quit_logs_deck_stopping() {
    let (io, _live_pins, _shutdowns) = TestIo::plain(peer(1), Vec::new());
    let deck = test_host(io, Vec::new(), None);
    let dir = tempfile::tempdir().expect("capture dir");
    let (_, events, _) = capture(dir.path(), || {
        let app = gpui::TestAppContext::single();
        let _host = app.update(|cx| crate::host::start(deck, cx));
        app.quit();
    });
    let stopping = find(&events, "deck stopping");
    assert_eq!(stopping["level"], "INFO", "case=stopping-level");
}
