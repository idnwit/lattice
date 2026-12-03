//! Shared harness of the dial rule tests: keys, a relay loop, an echo worker, fake relays.

#![expect(clippy::disallowed_types, reason = "test fake")]
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    unreachable_pub,
    dead_code,
    reason = "test harness helpers: a failure should abort the test; each test file uses a part"
)]

use lattice_key::{NodeId, NodeKey, SecretKeyBytes};
use lattice_link::{HomeRelay, LinkConfig, LinkHandle, Registration};
use lattice_quic::{QuicConn, QuicTransport};
use lattice_relay_proto::{DEFAULT_TTL, EngineOutput, Now, RelayEngine, RelayMsg, Token, encode};
use lattice_transport::{Conn, RecvStream, SendStream, Transport};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::net::UdpSocket;

pub fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

pub fn bind() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

/// Every source address a relay loop saw, in order.
pub type Seen = Arc<Mutex<Vec<SocketAddr>>>;

/// Until when a relay loop drops first contacts (`REGISTER` without a cookie).
pub type Deaf = Arc<Mutex<Option<Instant>>>;

/// A relay loop with the key of `seed`, mirroring `lattice-relay`'s driver. While [`Deaf`]
/// holds a time in the future it drops every `REGISTER` without a cookie: a relay that is
/// down for first contacts, while registered nodes keep their keepalives.
pub async fn spawn_relay_deaf(seed: u8) -> (HomeRelay, Seen, Deaf) {
    let relay_key = key(seed);
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    let mut engine = RelayEngine::new(relay_key.node_id(), DEFAULT_TTL, [7; 32]);
    let seen: Seen = Arc::default();
    let deaf: Deaf = Arc::default();
    let (log, until) = (seen.clone(), deaf.clone());
    tokio::spawn(async move {
        let start = Instant::now();
        let mut buf = vec![0u8; 2048];
        let mut n_tok = 0u8;
        loop {
            let (n, src) = sock.recv_from(&mut buf).await.unwrap();
            log.lock().unwrap().push(src);
            let first_contact = n == 137 && buf[0] == 0x01 && buf[121..137] == [0; 16];
            let deaf_now = until.lock().unwrap().is_some_and(|t| Instant::now() < t);
            if first_contact && deaf_now {
                continue;
            }
            n_tok = n_tok.wrapping_add(1);
            let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            let now = Now::new(start.elapsed(), unix.as_secs());
            match engine.handle(now, src, &buf[..n], Token::from_bytes([n_tok; 8])) {
                EngineOutput::Drop => {}
                EngineOutput::Reply(t) | EngineOutput::Forward(t) => {
                    sock.send_to(t.bytes(), t.dst()).await.unwrap();
                }
            }
        }
    });
    (HomeRelay::new(addr, relay_key.node_id()), seen, deaf)
}

pub async fn spawn_relay(seed: u8) -> HomeRelay {
    spawn_relay_deaf(seed).await.0
}

/// A fake relay at its own address that answers every `REGISTER` with a `COOKIE` naming
/// `relay_id` and never registers anyone. With `from_elsewhere` the `COOKIE` comes from
/// another socket.
pub async fn spawn_cookie_only(relay_id: NodeId, from_elsewhere: bool) -> SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let other = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        loop {
            let (n, src) = sock.recv_from(&mut buf).await.unwrap();
            if n != 137 || buf[0] != 0x01 {
                continue;
            }
            let nonce: [u8; 16] = buf[33..49].try_into().unwrap();
            let mut out = Vec::new();
            let msg = RelayMsg::Cookie {
                cookie: [5; 16],
                nonce,
                relay_id: Some(relay_id),
            };
            encode(&msg, &mut out);
            let via = if from_elsewhere { &other } else { &sock };
            via.send_to(&out, src).await.unwrap();
        }
    });
    addr
}

/// A UDP socket that reads and drops everything: nothing answers there.
pub async fn spawn_black_hole() -> SocketAddr {
    let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 2048];
        loop {
            drop(sock.recv_from(&mut buf).await);
        }
    });
    addr
}

/// Binds the link for `cfg` and starts a node on it.
pub async fn start(cfg: LinkConfig) -> (QuicTransport, LinkHandle) {
    let (parts, link) = lattice_link::bind(cfg).await.unwrap();
    (QuicTransport::start(parts).unwrap(), link)
}

/// Waits until the home registration of `link`'s node holds.
pub async fn registered(link: &LinkHandle) {
    let mut status = link.home().unwrap();
    loop {
        if matches!(
            status.borrow_and_update().registration(),
            Registration::Registered { .. }
        ) {
            return;
        }
        status.changed().await.unwrap();
    }
}

/// Echoes one bi stream, then keeps the connection until the peer closes it.
pub fn serve_echo(worker: QuicTransport) {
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

pub async fn ping(conn: &QuicConn) {
    let (mut tx, mut rx) = conn.open_bi().await.unwrap();
    tx.write_all(b"ping").await.unwrap();
    let mut buf = [0u8; 4];
    assert_eq!(rx.read(&mut buf).await.unwrap(), Some(4));
    assert_eq!(&buf, b"ping");
}

/// Echoes one bi stream on every connection, for many dials.
pub fn serve_echo_all(worker: QuicTransport) {
    tokio::spawn(async move {
        while let Ok((_peer, conn)) = worker.accept().await {
            tokio::spawn(async move {
                let Ok((mut tx, mut rx)) = conn.accept_bi().await else {
                    return;
                };
                let mut buf = [0u8; 4];
                if let Ok(Some(n)) = rx.read(&mut buf).await {
                    drop(tx.write_all(&buf[..n]).await);
                    drop(tx.finish());
                }
                let _closed = conn.accept_bi().await;
            });
        }
    });
}
