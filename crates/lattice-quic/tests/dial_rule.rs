//! Contract: the dial rule (specs/02-connectivity.md, rule 19a; D54). A contact's
//! `host:port` is a relay when a probe gets a `COOKIE`, else the node itself.

#![allow(
    clippy::unwrap_used,
    reason = "test harness helpers: a failure should abort the test"
)]

use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_quic::{QuicConfig, QuicTransport, RELAY_PROBE_WAIT};
use lattice_relay_proto::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, Token};
use lattice_transport::{Conn, HomeRelay, PathKind, RecvStream, SendStream, Transport};
use std::net::SocketAddr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn bind() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

/// Minimal relay loop with the key of `seed`. Mirrors `lattice-relay`'s driver.
async fn spawn_relay(seed: u8) -> HomeRelay {
    let relay_key = key(seed);
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let mut engine = RelayEngine::new(relay_key.node_id(), DEFAULT_TTL, [7; 32]);
    tokio::spawn(async move {
        let start = Instant::now();
        let mut buf = vec![0u8; 2048];
        let mut n_tok = 0u8;
        loop {
            let (n, src) = sock.recv_from(&mut buf).await.unwrap();
            n_tok = n_tok.wrapping_add(1);
            let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let now = Now::new(start.elapsed(), unix.as_secs());
            let out = engine.handle(now, src, &buf[..n], Token::from_bytes([n_tok; 8]));
            match out {
                EngineOutput::Drop => {}
                EngineOutput::Reply(t) | EngineOutput::Forward(t) => {
                    sock.send_to(t.bytes(), t.dst()).await.unwrap();
                }
                EngineOutput::Punch(ts) => {
                    for t in ts {
                        sock.send_to(t.bytes(), t.dst()).await.unwrap();
                    }
                }
            }
        }
    });
    HomeRelay::new(addr, relay_key.node_id())
}

/// Echoes one bi stream, then keeps the connection until the peer closes it.
fn serve_echo(worker: QuicTransport) {
    tokio::spawn(async move {
        let (_peer, conn) = worker.accept().await.unwrap();
        let (mut tx, mut rx) = conn.accept_bi().await.unwrap();
        let mut buf = [0u8; 4];
        let n = rx.read(&mut buf).await.unwrap().unwrap();
        tx.write_all(&buf[..n]).await.unwrap();
        tx.finish().unwrap();
        let _closed = conn.accept_bi().await;
    });
}

async fn ping(conn: &lattice_quic::QuicConn) {
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    tx.write_all(b"ping").await.unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(rx.read(&mut buf).await.unwrap(), Some(4));
    assert_eq!(&buf, b"ping");
}

/// Rule 19a step 2 and rule 21: a direct-only dialer probes an unknown `host:port`, finds a
/// relay, pins its id on first contact, and reaches the node through it.
#[tokio::test]
async fn a_probe_finds_a_relay_and_pins_it_on_first_contact() {
    let relay = spawn_relay(120).await;
    let worker = QuicTransport::bind(QuicConfig::new(key(1), relay, bind()))
        .await
        .unwrap();
    let worker_id = worker.local_id();
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::direct(key(2), bind()).unwrap())
        .await
        .unwrap();
    let dialed = deck.dial_at(worker_id, relay.addr(), None).await.unwrap();
    assert_eq!(
        dialed.learned(),
        relay.relay_id(),
        "pinned on first contact"
    );
    let conn = dialed.into_conn();
    assert_eq!(conn.path().kind(), PathKind::Relay);
    ping(&conn).await;
}

/// Rule 19a step 3: no `COOKIE` within `RELAY_PROBE_WAIT` means the node itself. A
/// relay-mode dialer reaches a direct-only node through a separate transport.
#[tokio::test]
async fn a_silent_probe_dials_the_node_directly() {
    let relay = spawn_relay(121).await;
    let worker = QuicTransport::bind(QuicConfig::direct(key(1), bind()).unwrap())
        .await
        .unwrap();
    let (worker_id, at) = (worker.local_id(), worker.local_addr().unwrap());
    serve_echo(worker);
    let deck = QuicTransport::bind(QuicConfig::new(key(2), relay, bind()))
        .await
        .unwrap();
    let started = Instant::now();
    let dialed = deck.dial_at(worker_id, at, None).await.unwrap();
    assert!(
        started.elapsed() >= RELAY_PROBE_WAIT,
        "waited for the probe"
    );
    assert_eq!(dialed.learned(), None);
    let conn = dialed.into_conn();
    assert_eq!(conn.path().kind(), PathKind::Direct);
    ping(&conn).await;
}

/// Rule 19a step 1: the own home relay and a pinned relay are known; no probe runs.
#[tokio::test]
async fn a_known_relay_is_dialed_without_a_probe() {
    let (home, other) = (spawn_relay(122).await, spawn_relay(123).await);
    let w1 = QuicTransport::bind(QuicConfig::new(key(1), home, bind()))
        .await
        .unwrap();
    let w3 = QuicTransport::bind(QuicConfig::new(key(3), other, bind()))
        .await
        .unwrap();
    let (id1, id3) = (w1.local_id(), w3.local_id());
    serve_echo(w1);
    serve_echo(w3);
    let deck = QuicTransport::bind(QuicConfig::new(key(2), home, bind()))
        .await
        .unwrap();
    for (peer, at, pin) in [
        (id1, home.addr(), None),
        (id3, other.addr(), other.relay_id()),
    ] {
        let started = Instant::now();
        let dialed = deck.dial_at(peer, at, pin).await.unwrap();
        assert!(
            started.elapsed() < Duration::from_millis(900),
            "no probe wait"
        );
        assert_eq!(dialed.learned(), None, "nothing new to pin");
        ping(&dialed.into_conn()).await;
    }
}
