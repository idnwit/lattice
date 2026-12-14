#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use lattice_identity::NodeKey;
use lattice_link_contract::NodeId;
use lattice_link_contract::{Chain, PeerAddr, PeerState};
use lattice_node::{LivePinError, NodeHandle, NodeOpError, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use lattice_reliable_contract::ReliableError;
use lattice_reliable_quic::HANDSHAKE_TIMEOUT;
use lattice_rpc::RpcError;
use std::io::ErrorKind;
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

fn free_ports<const N: usize>() -> [u16; N] {
    let sockets: Vec<UdpSocket> = (0..N)
        .map(|_| UdpSocket::bind(loopback(0)).expect("reserve udp port"))
        .collect();
    let ports: Vec<u16> = sockets
        .iter()
        .map(|socket| socket.local_addr().expect("reserved local addr").port())
        .collect();
    ports.try_into().expect("exact port count")
}

struct LivePair {
    _dirs: [tempfile::TempDir; 2],
    worker: NodeHandle,
    deck: NodeHandle,
    worker_id: NodeId,
    worker_port: u16,
}

fn save_worker_config(dir: &Path, worker_port: u16, deck_id: NodeId) {
    let own = Chain::direct(loopback(worker_port));
    let mut config = Config::new(Role::Worker, vec![own], None).expect("worker config");
    let pin = PeerPin::new(deck_id, None, Vec::new()).expect("deck pin");
    config.upsert_peer(pin).expect("worker pin usable");
    save_config(dir, &config).expect("write worker config");
}

fn save_empty_deck_config(dir: &Path) {
    let config = Config::new(Role::Deck, Vec::new(), None).expect("deck config");
    save_config(dir, &config).expect("write deck config");
}

fn live_pair() -> LivePair {
    let dirs = [
        tempfile::tempdir().expect("worker dir"),
        tempfile::tempdir().expect("deck dir"),
    ];
    let worker_id = load_or_create_identity(dirs[0].path())
        .expect("worker identity")
        .node_id();
    let deck_id = load_or_create_identity(dirs[1].path())
        .expect("deck identity")
        .node_id();
    let [worker_port, deck_port] = free_ports();
    save_worker_config(dirs[0].path(), worker_port, deck_id);
    save_empty_deck_config(dirs[1].path());
    let start = |dir: &Path, port| {
        NodeRuntime::start(&NodeOptions::configured(dir.to_path_buf(), loopback(port)))
            .expect("start node")
    };
    let worker = start(dirs[0].path(), worker_port);
    let deck = start(dirs[1].path(), deck_port);
    LivePair {
        _dirs: dirs,
        worker,
        deck,
        worker_id,
        worker_port,
    }
}

fn wait_for_status(
    node: &NodeHandle,
    peer: NodeId,
    done: impl Fn(&lattice_node::PeerStatus) -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if node.peer_status(peer).is_some_and(|status| done(&status)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

fn worker_chain(port: u16) -> Vec<Chain> {
    vec![Chain::direct(loopback(port))]
}

fn distinct_chains(count: usize) -> Vec<Chain> {
    (0..count)
        .map(|index| Chain::direct(loopback(20_000 + index as u16)))
        .collect()
}

// PAIR-51: a persisted deck-side pin is installed in the running node without
// a restart, and its peer appears in the same status snapshot as startup pins.
#[test]
fn a_live_pin_installs_the_worker_and_reaches_up_without_restart() {
    let mut pair = live_pair();
    assert_eq!(
        pair.deck.peer_status(pair.worker_id),
        None,
        "case=no_startup_pin"
    );
    pair.deck
        .live_pin(pair.worker_id, worker_chain(pair.worker_port))
        .expect("live pin accepted");
    assert!(
        wait_for_status(&pair.deck, pair.worker_id, |status| {
            matches!(status.state, Some(PeerState::Connecting | PeerState::Up))
        }),
        "case=live_peer_in_status"
    );
    assert!(
        wait_for_status(&pair.deck, pair.worker_id, |status| {
            status.state == Some(PeerState::Up)
        }),
        "case=live_peer_up status={:?}",
        pair.deck.peer_status(pair.worker_id)
    );
    pair.worker.shutdown().expect("worker shutdown");
    pair.deck.shutdown().expect("deck shutdown");
}

// CX-57 through PAIR-51: reinstalling unchanged chains does not tear down the
// established session; replacing them follows add_chains replacement semantics.
#[test]
fn live_repins_keep_unchanged_sessions_and_replace_changed_chains() {
    let mut pair = live_pair();
    pair.deck
        .live_pin(pair.worker_id, worker_chain(pair.worker_port))
        .expect("live pin accepted");
    assert!(
        wait_for_status(&pair.deck, pair.worker_id, |status| {
            status.state == Some(PeerState::Up)
        }),
        "case=initially_up"
    );
    pair.deck
        .live_pin(pair.worker_id, worker_chain(pair.worker_port))
        .expect("unchanged repin accepted");
    let hold = Instant::now();
    while hold.elapsed() < Duration::from_millis(100) {
        assert_eq!(
            pair.deck
                .peer_status(pair.worker_id)
                .map(|status| status.state),
            Some(Some(PeerState::Up)),
            "case=unchanged_repin_keeps_up"
        );
        std::thread::sleep(Duration::from_millis(2));
    }

    let silent = UdpSocket::bind(loopback(0)).expect("silent replacement endpoint");
    let silent_port = silent.local_addr().expect("silent addr").port();
    pair.deck
        .live_pin(pair.worker_id, worker_chain(silent_port))
        .expect("changed repin accepted");
    assert!(
        wait_for_status(&pair.deck, pair.worker_id, |status| {
            status.state == Some(PeerState::Connecting) && status.path.is_none()
        }),
        "case=changed_chains_replace_session status={:?}",
        pair.deck.peer_status(pair.worker_id)
    );
    pair.worker.shutdown().expect("worker shutdown");
    pair.deck.shutdown().expect("deck shutdown");
}

#[test]
fn a_live_pin_to_self_is_rejected_without_runtime_state() {
    let dir = tempfile::tempdir().expect("tempdir");
    save_empty_deck_config(dir.path());
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    let local = node.local_id();
    let result = node.live_pin(local, worker_chain(free_port()));
    assert_eq!(
        result,
        Err(LivePinError::SelfPeer),
        "case=self_peer_rejected"
    );
    assert_eq!(
        LivePinError::SelfPeer.code(),
        "node.self_peer",
        "case=self_peer_stable_code"
    );
    assert_eq!(node.peer_status(local), None, "case=no_self_runtime_state");
    assert!(
        node.status_snapshot().is_empty(),
        "case=corrupt_free_status"
    );
    node.shutdown().expect("shutdown");
}

// The pairing budget for a node's own advertised `[node] chains` does not
// apply to a pinned peer's externally supplied address set.
#[test]
fn peer_chain_counts_are_not_limited_by_the_own_chain_budget() {
    let dir = tempfile::tempdir().expect("tempdir");
    save_empty_deck_config(dir.path());
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    let peer = NodeKey::from_seed([43; 32]).node_id();
    let result = node.live_pin(peer, distinct_chains(17));
    assert!(
        result.is_ok(),
        "case=no_node_side_peer_chain_count_limit result={result:?}"
    );
    assert!(
        wait_for_status(&node, peer, |status| status.state.is_some()),
        "case=many_peer_chain_input_applied status={:?}",
        node.peer_status(peer)
    );
    node.shutdown().expect("shutdown");
}

#[test]
fn an_invalid_live_pin_is_rejected_without_runtime_state() {
    let mut pair = live_pair();
    let invalid = NodeId::from_bytes([0xff; 32]);
    let result = pair.deck.live_pin(invalid, worker_chain(pair.worker_port));
    assert!(
        matches!(result, Err(LivePinError::InvalidPeer)),
        "case=invalid_peer result={result:?}"
    );
    assert_eq!(
        pair.deck.peer_status(invalid),
        None,
        "case=no_invalid_runtime_state"
    );
    assert!(
        pair.deck.status_snapshot().is_empty(),
        "case=corrupt_free_status"
    );
    pair.worker.shutdown().expect("worker shutdown");
    pair.deck.shutdown().expect("deck shutdown");
}

#[test]
fn a_live_pin_after_shutdown_is_closed() {
    let dir = tempfile::tempdir().expect("tempdir");
    save_empty_deck_config(dir.path());
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    node.shutdown().expect("shutdown");
    let peer = NodeKey::from_seed([35; 32]).node_id();
    assert_eq!(
        node.live_pin(peer, worker_chain(free_port())),
        Err(LivePinError::Closed),
        "case=closed_after_shutdown"
    );
}

fn udp_read_timed_out(result: std::io::Result<(usize, SocketAddr)>) -> bool {
    matches!(
        result,
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
    )
}

// Replacement of a sessionless peer must not re-initiate on the old chain
// before the new chain set is installed. Five is the hybrid handshake's
// bounded transmission budget; the sleep lets its final failover close the
// half-open state after the last transmission.
#[test]
fn replacement_after_exhausted_initiation_uses_only_the_new_chains() {
    let dir = tempfile::tempdir().expect("tempdir");
    save_empty_deck_config(dir.path());
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(0),
    ))
    .expect("start node");
    let old = UdpSocket::bind(loopback(0)).expect("old chain endpoint");
    let new = UdpSocket::bind(loopback(0)).expect("new chain endpoint");
    let old_port = old.local_addr().expect("old addr").port();
    let new_port = new.local_addr().expect("new addr").port();
    let peer = NodeKey::from_seed([42; 32]).node_id();
    node.live_pin(peer, worker_chain(old_port))
        .expect("initial live pin accepted");

    let mut buf = [0_u8; 2048];
    old.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("old read timeout");
    for attempt in 0..5 {
        assert!(
            old.recv_from(&mut buf).is_ok(),
            "case=handshake_attempt_{attempt}"
        );
    }
    std::thread::sleep(Duration::from_millis(500));
    node.live_pin(peer, worker_chain(new_port))
        .expect("replacement live pin accepted");

    new.set_read_timeout(Some(Duration::from_secs(2)))
        .expect("new read timeout");
    assert!(
        new.recv_from(&mut buf).is_ok(),
        "case=replacement_chain_initiates"
    );
    // Any stale-chain initiation is ordered before the replacement-chain
    // INIT now observed above, so it is already queued on loopback.
    old.set_read_timeout(Some(Duration::from_millis(100)))
        .expect("old stale-read timeout");
    assert!(
        udp_read_timed_out(old.recv_from(&mut buf)),
        "case=no_stale_chain_reinitiation"
    );
    node.shutdown().expect("shutdown");
}
