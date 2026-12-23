//! Pending pins and the control socket of a running node, over loopback.
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use lattice_link_contract::{Chain, NodeId};
use lattice_node::{
    ControlClient, ControlError, DataDirLock, NODE_SOCKET, NodeHandle, NodeOptions, NodeRuntime,
    PairingHandle, PinState,
};
use lattice_pairing::{
    Config, PeerPin, Role, load_config, load_or_create_identity, parse_payload,
    render_config_payload, save_config, upsert_and_save_config,
};
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, UdpSocket};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Hang backstop for one step, not a latency bound.
const DEADLINE: Duration = Duration::from_secs(20);

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_port() -> u16 {
    UdpSocket::bind(loopback(0))
        .expect("reserve")
        .local_addr()
        .expect("addr")
        .port()
}

/// One node data dir and the UDP port its node binds.
struct Site {
    dir: tempfile::TempDir,
    port: u16,
}

impl Site {
    fn new(role: Role) -> Self {
        let dir = tempfile::tempdir().expect("data dir");
        let port = free_port();
        write_config(dir.path(), role, port);
        Self { dir, port }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn id(&self) -> NodeId {
        load_or_create_identity(self.path())
            .expect("identity")
            .node_id()
    }

    fn payload(&self) -> String {
        let config = load_config(self.path()).expect("config");
        let key = load_or_create_identity(self.path()).expect("identity");
        render_config_payload(&config, &key)
    }

    fn node(&self) -> NodeHandle {
        let options = NodeOptions::configured(self.path().into(), loopback(self.port));
        NodeRuntime::start(&options).expect("node")
    }

    /// A node with its pairing service and `ttl`.
    fn serve(&self, ttl: Duration) -> (NodeHandle, PairingHandle) {
        let lock = DataDirLock::acquire(self.path()).expect("lock");
        let mut node = self.node();
        let pairing = node
            .start_pairing_with_ttl(self.path(), lock, ttl)
            .expect("pairing");
        (node, pairing)
    }

    /// The pin this site makes of `other`'s payload.
    fn pin_of(&self, other: &Self, role: Role) -> PeerPin {
        parse_payload(&other.payload(), self.id(), role).expect("payload")
    }

    fn pinned(&self, peer: NodeId) -> bool {
        let config = load_config(self.path()).expect("config");
        config.peers().iter().any(|pin| pin.peer_id() == peer)
    }

    fn config_bytes(&self) -> Vec<u8> {
        std::fs::read(self.path().join("config.toml")).expect("config")
    }
}

fn write_config(dir: &Path, role: Role, port: u16) {
    let chains = match role {
        Role::Worker => vec![Chain::direct(loopback(port))],
        Role::Deck => Vec::new(),
    };
    let config = Config::new(role, chains, None).expect("config");
    save_config(dir, &config).expect("save");
}

fn state_is(pairing: &PairingHandle, peer: NodeId, want: PinState) -> bool {
    pairing.states().borrow().get(&peer) == Some(&want)
}

fn wait_until(case: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < DEADLINE, "case={case} timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_unconnected_pin_expires_and_leaves_other_peers_alone() {
    let (worker, deck, other) = (
        Site::new(Role::Worker),
        Site::new(Role::Deck),
        Site::new(Role::Deck),
    );
    let mut config = load_config(worker.path()).expect("config");
    let saved = worker.pin_of(&other, Role::Worker);
    upsert_and_save_config(worker.path(), &mut config, saved).expect("seed");
    let before = worker.config_bytes();
    let (worker_node, pairing) = worker.serve(Duration::from_secs(5));

    pairing
        .add(worker.pin_of(&deck, Role::Worker))
        .expect("add");
    let gone = PinState::Expired { kept: false };
    wait_until("expired", || state_is(&pairing, deck.id(), gone));
    assert_eq!(worker.config_bytes(), before, "case=nothing_written");
    wait_until("status", || worker_node.peer_status(deck.id()).is_none());
    let other_live = worker_node.peer_status(other.id()).is_some();
    assert!(other_live, "case=other_live");

    // The dropped peer cannot connect any more.
    let options = NodeOptions::configured(deck.path().into(), loopback(deck.port));
    let mut config = load_config(deck.path()).expect("config");
    let pin = deck.pin_of(&worker, Role::Deck);
    upsert_and_save_config(deck.path(), &mut config, pin).expect("pin");
    let deck_node = NodeRuntime::start(&options).expect("deck node");
    let dial = deck_node.connect_with_timeout(worker.id(), Duration::from_secs(2));
    assert!(dial.is_err(), "case=no_access");
    // Control: the same dial succeeds once the worker pins the deck again.
    pairing
        .add(worker.pin_of(&deck, Role::Worker))
        .expect("add again");
    deck_node
        .connect_with_timeout(worker.id(), DEADLINE)
        .expect("access restored");
}

#[test]
fn the_socket_is_owner_only_and_replaces_the_file_a_crash_left() {
    let worker = Site::new(Role::Worker);
    let socket = worker.path().join(NODE_SOCKET);
    // What a crash leaves: a bound socket file nobody answers.
    drop(std::os::unix::net::UnixListener::bind(&socket).expect("stale"));
    assert!(
        ControlClient::connect(worker.path())
            .expect("stale")
            .is_none(),
        "case=stale_is_no_node"
    );
    let (mut node, _) = worker.serve(DEADLINE);
    let mode = std::fs::metadata(&socket).expect("socket").permissions();
    assert_eq!(mode.mode() & 0o777, 0o600, "case=owner_only");
    let second = DataDirLock::acquire(worker.path()).expect_err("in use");
    assert_eq!(second.code(), "node.in_use", "case=second_node");
    node.shutdown().expect("shutdown");
    assert!(!socket.exists(), "case=removed_at_shutdown");
    DataDirLock::acquire(worker.path()).expect("released");
}

fn raw(site: &Site, request: &[u8]) -> String {
    let mut stream = UnixStream::connect(site.path().join(NODE_SOCKET)).expect("connect");
    stream.set_read_timeout(Some(DEADLINE)).expect("timeout");
    // The node may answer and close before the whole request is written.
    drop(stream.write_all(request));
    drop(stream.shutdown(Shutdown::Write));
    let mut answer = String::new();
    drop(stream.read_to_string(&mut answer));
    answer
}

#[test]
fn malformed_oversized_and_silent_clients_are_refused() {
    let worker = Site::new(Role::Worker);
    let _served = worker.serve(DEADLINE);
    let huge = [b"invite 16384\n".as_slice(), &[b'x'; 16 * 1024]].concat();
    let bad = "error pair.json\n";
    let cases: [(&str, &[u8], &str); 6] = [
        ("no_length", b"invite\n", bad),
        ("not_utf8", b"invite 1\n\xff", bad),
        ("short_payload", b"invite 9\n{}", bad),
        ("endless_line", &[b'x'; 64], bad),
        ("oversized", &huge, bad),
        ("unknown", b"status 2\n{}", "error node.unsupported\n"),
    ];
    for (case, request, want) in cases {
        assert_eq!(raw(&worker, request), want, "case={case}");
    }
    // A silent client is dropped, and others are served meanwhile.
    let mut silent = UnixStream::connect(worker.path().join(NODE_SOCKET)).expect("connect");
    silent.set_read_timeout(Some(DEADLINE)).expect("timeout");
    assert_eq!(raw(&worker, b"x"), bad, "case=not_blocked");
    let mut answer = String::new();
    silent
        .read_to_string(&mut answer)
        .expect("closed by the node");
    assert_eq!(answer, bad, "case=silent");
}

#[cfg(target_os = "linux")]
#[test]
fn a_data_dir_longer_than_a_socket_path_still_serves() {
    let root = tempfile::tempdir().expect("root");
    let long: PathBuf = root.path().join("d".repeat(100)).join("e".repeat(100));
    std::fs::create_dir_all(&long).expect("long dir");
    let port = free_port();
    write_config(&long, Role::Worker, port);
    let lock = DataDirLock::acquire(&long).expect("lock");
    let options = NodeOptions::configured(long.clone(), loopback(port));
    let mut node = NodeRuntime::start(&options).expect("node");
    node.start_pairing_with_ttl(&long, lock, DEADLINE)
        .expect("pairing");
    let mut client = ControlClient::connect(&long)
        .expect("connect")
        .expect("running");
    client.send("status", "").expect("send");
    let answer = client.line(DEADLINE).expect("answer");
    assert_eq!(answer, "error node.unsupported", "case=served");
    let refused: ControlError = DataDirLock::acquire(&long).expect_err("held");
    assert_eq!(refused.code(), "node.in_use", "case=locked");
}

#[path = "pairing/invite.rs"]
mod invite;
