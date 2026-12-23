#![expect(
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

//! `NodeOptions::configured` takes the relay from `[relay] addr` (PAIR-36,
//! LD-4); an absent table registers nowhere (PAIR-39).

use lattice_link_contract::{Chain, NodeId, PeerAddr};
use lattice_node::{NodeOptions, NodeRuntime};
use lattice_pairing::{CONFIG_FILE, Config, PeerPin, Role, load_or_create_identity, save_config};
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
        .expect("local addr")
        .port()
}

/// A worker config pinning one unrelated deck, with `relay` as `[relay]`.
fn write_config(dir: &Path, port: u16, relay: Option<SocketAddr>) {
    let mut config =
        Config::new(Role::Worker, vec![Chain::direct(loopback(port))], None).expect("config");
    let deck: NodeId = lattice_identity::NodeKey::from_seed([5; 32]).node_id();
    let pin = PeerPin::new(
        deck,
        None,
        vec![PeerAddr::new(deck, Chain::direct(loopback(1)))],
    )
    .expect("pin");
    config.upsert_peer(pin).expect("pin usable");
    save_config(dir, &config).expect("write config");
    if let Some(relay) = relay {
        let path = dir.join(CONFIG_FILE);
        let text = std::fs::read_to_string(&path).expect("read config");
        let text = text.replacen(
            "[[peers]]",
            &format!("[relay]\naddr = \"udp://{relay}\"\n\n[[peers]]"),
            1,
        );
        std::fs::write(&path, text).expect("rewrite config");
    }
}

/// Whether `socket` receives any datagram within `limit`.
fn hears(socket: &UdpSocket, limit: Duration) -> bool {
    socket.set_read_timeout(Some(limit)).expect("timeout");
    let mut buf = [0_u8; 2048];
    socket.recv_from(&mut buf).is_ok()
}

#[test]
fn a_configured_relay_receives_registration_and_an_absent_one_none() {
    for configured in [true, false] {
        let dir = tempfile::tempdir().expect("dir");
        load_or_create_identity(dir.path()).expect("identity");
        let relay = UdpSocket::bind(loopback(0)).expect("fake relay");
        let relay_addr = relay.local_addr().expect("relay addr");
        let port = free_port();
        write_config(dir.path(), port, configured.then_some(relay_addr));
        let mut node = NodeRuntime::start(&NodeOptions::configured(
            dir.path().to_path_buf(),
            loopback(port),
        ))
        .expect("start");
        let heard = hears(&relay, Duration::from_millis(1_500));
        node.shutdown().expect("shutdown");
        assert_eq!(heard, configured, "case=configured_{configured}");
    }
}

// PAIR-77: a `[relay]` table left in a deck's config is ignored.
#[test]
fn a_deck_never_registers_at_a_relay_in_its_config() {
    let dir = tempfile::tempdir().expect("dir");
    load_or_create_identity(dir.path()).expect("identity");
    let relay = UdpSocket::bind(loopback(0)).expect("fake relay");
    let port = free_port();
    write_config(
        dir.path(),
        port,
        Some(relay.local_addr().expect("relay addr")),
    );
    let path = dir.path().join(CONFIG_FILE);
    let text = std::fs::read_to_string(&path).expect("read config");
    std::fs::write(&path, text.replace("\"worker\"", "\"deck\"")).expect("rewrite config");
    let mut node = NodeRuntime::start(&NodeOptions::configured(
        dir.path().to_path_buf(),
        loopback(port),
    ))
    .expect("start");
    let heard = hears(&relay, Duration::from_millis(1_500));
    node.shutdown().expect("shutdown");
    assert!(!heard, "case=pair_77");
}

// LD-5: a caller that already holds the startup snapshot hands it over;
// the node never reads config.toml again.
#[test]
fn a_given_snapshot_is_used_without_reading_the_file() {
    let dir = tempfile::tempdir().expect("dir");
    load_or_create_identity(dir.path()).expect("identity");
    let relay = UdpSocket::bind(loopback(0)).expect("fake relay");
    let port = free_port();
    write_config(
        dir.path(),
        port,
        Some(relay.local_addr().expect("relay addr")),
    );
    let snapshot = lattice_pairing::load_config(dir.path()).expect("snapshot");
    std::fs::remove_file(dir.path().join(CONFIG_FILE)).expect("drop file");
    let mut node = NodeRuntime::start_with_config(
        &NodeOptions::configured(dir.path().to_path_buf(), loopback(port)),
        snapshot,
    )
    .expect("start from snapshot");
    let heard = hears(&relay, Duration::from_millis(1_500));
    node.shutdown().expect("shutdown");
    assert!(heard, "case=snapshot relay used");
}
