#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, PeerAddr};
use lattice_node::{NodeOpError, NodeOptions, NodeRuntime};
use lattice_pairing::{Config, PeerPin, Role, load_or_create_identity, save_config};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::Path;
use std::time::Duration;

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
