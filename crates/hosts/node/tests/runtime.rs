#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use lattice_identity::NodeKey;
use lattice_link_contract::NodeId;
use lattice_link_contract::{Chain, PeerAddr};
use lattice_node::{NodeHandle, NodeOpError, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_reliable_contract::ReliableError;
use lattice_reliable_quic::HANDSHAKE_TIMEOUT;
use lattice_rpc::RpcError;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};

fn loopback(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn free_port() -> u16 {
    UdpSocket::bind(loopback(0))
        .expect("reserve udp port")
        .local_addr()
        .expect("reserved local addr")
        .port()
}

fn options(dir: &Path, bind: u16, relay: u16) -> NodeOptions {
    NodeOptions::new(dir.to_path_buf(), loopback(bind), loopback(relay))
}

fn pin_peer(config: &mut Config, peer: lattice_link_contract::NodeId, port: u16) {
    let chain = Chain::direct(loopback(port));
    let pin = PeerPin::new(peer, None, vec![PeerAddr::new(peer, chain)]).expect("valid pin");
    config.upsert_peer(pin).expect("pin usable for deck");
}

fn write_deck_config(dir: &Path, peer: lattice_link_contract::NodeId, peer_port: u16) -> Config {
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("valid deck config");
    pin_peer(&mut config, peer, peer_port);
    save_config(dir, &config).expect("write config");
    config
}

#[test]
fn missing_or_invalid_config_is_fatal_before_runtime_startup() {
    let missing = tempfile::tempdir().expect("tempdir");
    let result = NodeRuntime::start(&options(missing.path(), 0, free_port()));
    assert!(
        matches!(
            result,
            Err(lattice_node::NodeError::Pairing(
                lattice_pairing::PairingError::ConfigIo { .. }
            ))
        ),
        "case=missing_config"
    );

    let invalid = tempfile::tempdir().expect("tempdir");
    std::fs::write(invalid.path().join("config.toml"), "not toml").expect("write invalid");
    let result = NodeRuntime::start(&options(invalid.path(), 0, free_port()));
    assert!(
        matches!(
            result,
            Err(lattice_node::NodeError::Pairing(
                lattice_pairing::PairingError::ConfigParse
            ))
        ),
        "case=invalid_config"
    );
}

#[test]
fn valid_startup_loads_identity_and_publishes_startup_peer_snapshot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let peer = NodeKey::from_seed([31; 32]).node_id();
    write_deck_config(dir.path(), peer, free_port());
    let mut node = NodeRuntime::start(&options(dir.path(), 0, free_port())).expect("start node");

    let persisted = load_or_create_identity(dir.path()).expect("identity persisted");
    assert_eq!(node.local_id(), persisted.node_id(), "case=identity");
    let status = node.peer_status(peer).expect("startup peer in snapshot");
    assert!(status.state.is_some(), "case=state_snapshot");
    assert!(
        node.status_snapshot().contains_key(&peer),
        "case=map_snapshot"
    );
    assert_eq!(node.link_error_count(), 0, "case=no_startup_link_error");

    let unpinned = NodeKey::from_seed([32; 32]).node_id();
    let connect = node.connect_with_timeout(unpinned, Duration::from_millis(20));
    assert!(
        matches!(connect, Err(NodeOpError::Deadline)),
        "case=connect_deadline"
    );
    node.shutdown().expect("clean shutdown");
    node.shutdown().expect("idempotent shutdown");
}

/// Startup turns settle well within this; it is not a latency bound.
const SETTLE: Duration = Duration::from_millis(200);
/// Idle window: a fixed 10 ms tick would wake the owner about 50 times.
const IDLE_WINDOW: Duration = Duration::from_millis(500);

// LD-13: with no peer, no relay, and no command, nothing is due, so the
// owner blocks for the whole window and its wakeup count stays flat.
#[test]
fn an_idle_node_never_wakes_its_owner() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = Config::new(Role::Deck, Vec::new(), None).expect("valid deck config");
    save_config(dir.path(), &config).expect("write config");
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    std::thread::sleep(SETTLE);
    let before = node.owner_wakeups();
    std::thread::sleep(IDLE_WINDOW);
    let idle = node.owner_wakeups().saturating_sub(before);
    node.shutdown().expect("shutdown ends a blocked owner");
    assert_eq!(idle, 0, "case=idle_wakeups");
}

/// A node pinning one peer whose direct chain is a socket that never answers.
fn silent_peer_node(seed: u8) -> (tempfile::TempDir, UdpSocket, NodeId, NodeHandle) {
    let dir = tempfile::tempdir().expect("tempdir");
    let silent = UdpSocket::bind(loopback(0)).expect("silent peer");
    let peer = NodeKey::from_seed([seed; 32]).node_id();
    let port = silent.local_addr().expect("silent addr").port();
    let mut config = Config::new(Role::Deck, Vec::new(), None).expect("valid deck config");
    pin_peer(&mut config, peer, port);
    save_config(dir.path(), &config).expect("write config");
    let node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    (dir, silent, peer, node)
}

// LD-13: link timers fire with no fixed tick: the hybrid link retries an
// unanswered Noise handshake initiation from its deadline alone. This is
// the link layer, not QUIC; see the next test for a QUIC timer.
#[test]
fn an_unanswered_link_handshake_is_retried_by_its_timer() {
    let (_dir, silent, _peer, mut node) = silent_peer_node(33);
    silent
        .set_read_timeout(Some(Duration::from_secs(5)))
        .expect("read timeout");
    let mut buf = [0_u8; 2048];
    let heard = (0..3)
        .take_while(|_| silent.recv_from(&mut buf).is_ok())
        .count();
    node.shutdown().expect("shutdown");
    assert_eq!(heard, 3, "case=initial_and_retries");
}

// LD-13 and RL-20: a QUIC timer fires with no fixed tick: a dial to a silent
// pinned peer fails as `Unreachable` from the QUIC handshake deadline, while
// the owner wakes far less often than a 10 ms tick would.
#[test]
fn a_quic_handshake_timeout_fires_without_a_tick() {
    let (_dir, _silent, peer, mut node) = silent_peer_node(34);
    let before = node.owner_wakeups();
    let started = Instant::now();
    let unreachable = matches!(
        node.connect_with_timeout(peer, HANDSHAKE_TIMEOUT.saturating_mul(3)),
        Err(NodeOpError::Rpc(RpcError::Reliable(
            ReliableError::Unreachable
        )))
    );
    let waited = started.elapsed();
    let wakeups = u128::from(node.owner_wakeups().saturating_sub(before));
    node.shutdown().expect("shutdown");
    assert!(unreachable, "case=handshake_timeout_unreachable");
    assert!(waited >= HANDSHAKE_TIMEOUT, "case=not_before_deadline");
    let tick_wakeups = waited.as_millis() / 10;
    assert!(
        wakeups < tick_wakeups / 4,
        "case=far_fewer_than_a_tick wakeups={wakeups} tick={tick_wakeups}"
    );
}
