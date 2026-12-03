//! Contract: two nodes connect through an in-process relay on localhost.

#![allow(
    clippy::unwrap_used,
    reason = "test harness helpers: a failure should abort the test"
)]

use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::{HomeRelay, LinkConfig, LinkHandle, Registration};
use lattice_quic::QuicTransport;
use lattice_relay_proto::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, SEND_HEADER_LEN, Token};
use lattice_transport::{
    CloseReason, Conn, PathKind, RecvStream, SendStream, Transport, TransportError,
};
use std::net::SocketAddr;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;

/// Binds the link for `cfg` and starts a node on it.
async fn start(cfg: LinkConfig) -> (QuicTransport, LinkHandle) {
    let (parts, link) = lattice_link::bind(cfg).await.unwrap();
    (QuicTransport::start(parts).unwrap(), link)
}

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

/// Minimal relay loop for tests. Mirrors `lattice-relay`'s driver.
async fn spawn_relay(bind: &str) -> HomeRelay {
    spawn_relay_keyed(bind, 100).await
}

/// [`spawn_relay`] with the relay key of `seed`.
async fn spawn_relay_keyed(bind: &str, seed: u8) -> HomeRelay {
    let relay_key = key(seed);
    let sock = UdpSocket::bind(bind).await.unwrap();
    let addr: SocketAddr = sock.local_addr().unwrap();
    let mut engine = RelayEngine::new(relay_key.node_id(), DEFAULT_TTL, [7; 32]);
    tokio::spawn(async move {
        let start = Instant::now();
        let mut buf = vec![0u8; 2048];
        let mut n_tok = 0u8;
        loop {
            let (n, src) = sock.recv_from(&mut buf).await.unwrap();
            // Paths rule 7: 1200-byte QUIC payload + the 41-byte SEND header.
            assert!(
                n <= 1200 + SEND_HEADER_LEN,
                "datagram of {n} bytes to the relay"
            );
            n_tok = n_tok.wrapping_add(1);
            let unix_secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let out = engine.handle(
                Now::new(start.elapsed(), unix_secs),
                src,
                &buf[..n],
                Token::from_bytes([n_tok; 8]),
            );
            match out {
                EngineOutput::Drop => {}
                EngineOutput::Reply(t) | EngineOutput::Forward(t) => {
                    sock.send_to(t.bytes(), t.dst()).await.unwrap();
                }
            }
        }
    });
    HomeRelay::new(addr, relay_key.node_id())
}

#[tokio::test]
async fn connect_via_relay_then_echo_on_a_bi_stream() {
    echo_via_relay("127.0.0.1:0").await;
}

/// Paths rule 9: on an IPv6 socket quinn sees peers in v4-mapped form.
#[tokio::test]
async fn connect_via_relay_on_ipv6_sockets() {
    echo_via_relay("[::1]:0").await;
}

async fn echo_via_relay(at: &str) {
    let relay = spawn_relay(at).await;
    let bind: SocketAddr = at.parse().unwrap();
    let (worker, _worker_link) = start(LinkConfig::relay(key(1), relay, bind)).await;
    let (deck, _deck_link) = start(LinkConfig::relay(key(2), relay, bind)).await;
    let worker_id = worker.local_id();

    tokio::spawn(async move {
        let (_peer, conn) = worker.accept().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let mut buf = [0u8; 4];
        let n = rx.read(&mut buf).await.unwrap().unwrap();
        tx.write_all(&buf[..n]).await.unwrap();
        tx.finish().unwrap();
        // Keep the worker endpoint alive until the deck has read the echo.
        let _closed = conn.accept_bi().await;
    });

    let conn = deck.connect(worker_id).await.unwrap();
    assert_eq!(conn.remote_id(), worker_id);
    assert_eq!(
        conn.path().kind(),
        PathKind::Relay,
        "connect is relay-first"
    );
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    tx.write_all(b"ping").await.unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(rx.read(&mut buf).await.unwrap(), Some(4));
    assert_eq!(&buf, b"ping");
}

/// Connect sequence rule 3: no registration within 5 s fails instead of hanging.
#[tokio::test]
async fn connect_without_a_reachable_relay_is_unreachable() {
    // A bound socket that never answers stands in for a dead relay.
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let relay = HomeRelay::new(silent.local_addr().unwrap(), key(100).node_id());
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (deck, _deck_link) = start(LinkConfig::relay(key(2), relay, bind)).await;
    let started = Instant::now();
    let err = deck.connect(key(1).node_id()).await.unwrap_err();
    assert_eq!(err, TransportError::Unreachable);
    assert!(started.elapsed() < std::time::Duration::from_secs(7));
}

/// specs/10-settings.md, rule 35: a new home relay applies on the live transport.
#[tokio::test]
async fn a_home_relay_change_re_registers_without_rebinding() {
    // The worker starts at a relay that never answers, then moves to a live one.
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let dead = HomeRelay::new(silent.local_addr().unwrap(), key(101).node_id());
    let live = spawn_relay_keyed("127.0.0.1:0", 102).await;
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (worker, worker_link) = start(LinkConfig::relay(key(1), dead, bind)).await;
    let before = worker_link.local_addr();
    assert!(worker_link.set_home(live).await);
    assert_eq!(worker_link.local_addr(), before, "same socket");
    let (deck, _deck_link) = start(LinkConfig::relay(key(2), live, bind)).await;
    let worker_id = worker.local_id();
    tokio::spawn(async move {
        let (_peer, conn) = worker.accept().await.unwrap();
        let _closed = conn.accept_bi().await;
    });
    let conn = deck.connect(worker_id).await.unwrap();
    assert_eq!(conn.remote_id(), worker_id);
}

#[tokio::test]
async fn direct_mode_has_no_home_relay() {
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (_t, link) = start(LinkConfig::direct(key(1), bind).unwrap()).await;
    assert!(link.home().is_none());
    assert!(link.relay_statuses().is_empty());
}

/// Accepts one connection and keeps it until the peer closes it.
fn serve_one(worker: QuicTransport) {
    tokio::spawn(async move {
        let (_peer, conn) = worker.accept().await.unwrap();
        let _closed = conn.accept_bi().await;
    });
}

/// D49, specs/02-connectivity.md rules 19–20: a dialer registers at the target's relay and
/// connects there; peers on different home relays connect. The extra registration ends
/// with its connection (01-transport.md, Connect sequence step 7).
#[tokio::test]
async fn peers_on_different_home_relays_connect() {
    let (worker_home, deck_home) = (
        spawn_relay_keyed("127.0.0.1:0", 110).await,
        spawn_relay_keyed("127.0.0.1:0", 111).await,
    );
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (worker, _worker_link) = start(LinkConfig::relay(key(1), worker_home, bind)).await;
    let (deck, deck_link) = start(LinkConfig::relay(key(2), deck_home, bind)).await;
    let worker_id = worker.local_id();
    let worker_relay_id = worker_home.relay_id().unwrap();
    serve_one(worker);
    let dialed = deck.dial_at(worker_id, worker_home.addr(), Some(worker_relay_id));
    let conn = dialed.await.unwrap().into_conn();
    let (mut tx, _rx) = conn.open_bi().await.unwrap();
    tx.write_all(b"ping").await.unwrap();
    let relays: Vec<_> = deck_link
        .relay_statuses()
        .iter()
        .map(|s| s.relay())
        .collect();
    assert_eq!(relays, [deck_home.addr(), worker_home.addr()], "home first");
    conn.close(CloseReason::Refused);
    let ended = async {
        while deck_link.relay_statuses().len() > 1 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(std::time::Duration::from_secs(2), ended)
        .await
        .expect("the extra registration ends with its last connection");
}

/// specs/02-connectivity.md rule 21, 01-transport.md Relay rules 25–26: an unpinned home
/// relay pins the id of its first `COOKIE` and registers.
#[tokio::test]
async fn an_unpinned_node_pins_the_relay_id_on_first_contact() {
    let relay = spawn_relay_keyed("127.0.0.1:0", 112).await;
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let unpinned = HomeRelay::unpinned(relay.addr());
    let (worker, worker_link) = start(LinkConfig::relay(key(1), unpinned, bind)).await;
    let mut status = worker_link.home().unwrap();
    let registered =
        status.wait_for(|s| matches!(s.registration(), Registration::Registered { .. }));
    let got = *tokio::time::timeout(std::time::Duration::from_secs(5), registered)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.relay_id(), relay.relay_id());
    let (deck, _deck_link) = start(LinkConfig::relay(key(2), relay, bind)).await;
    let worker_id = worker.local_id();
    serve_one(worker);
    assert_eq!(
        deck.connect(worker_id).await.unwrap().remote_id(),
        worker_id
    );
}

/// specs/02-connectivity.md rule 23: a peer's relay that shows another id than the peer's
/// address fails the dial with `relay.id_mismatch`, at once after `ID_MISMATCH_LIMIT`
/// mismatched `COOKIE`s, not after the 5 s budget.
#[tokio::test]
async fn a_dial_through_a_relay_with_another_id_fails_with_relay_id_mismatch() {
    let (worker_home, deck_home) = (
        spawn_relay_keyed("127.0.0.1:0", 113).await,
        spawn_relay_keyed("127.0.0.1:0", 114).await,
    );
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (deck, deck_link) = start(LinkConfig::relay(key(2), deck_home, bind)).await;
    let started = Instant::now();
    let dialed = deck.dial_at(
        key(1).node_id(),
        worker_home.addr(),
        Some(key(99).node_id()),
    );
    let err = dialed.await.unwrap_err();
    assert_eq!(err, TransportError::RelayIdMismatch);
    assert_eq!(err.code(), "relay.id_mismatch");
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(
        deck_link.relay_statuses().len(),
        1,
        "the failed registration ended"
    );
}
