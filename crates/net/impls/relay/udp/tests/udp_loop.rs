//! The UDP relay event loop on loopback sockets: forwarding, idle quiet, and expiry wakeups
//! (docs/specs/operations/04-relay.md RB-11 to RB-13).

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test failures are explicit harness failures"
)]

use bytes::Bytes;
use lattice_relay_proto::{
    RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision, worker_tag,
};
use lattice_relay_udp::UdpRelayLoop;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{sleep, timeout};

type Peer = [u8; 32];
type Verifier = fn(&Peer, &[u8; 32], &[u8; 64]) -> VerifyDecision;
type Mac = fn(&[u8]) -> [u8; 32];
type Relay = UdpRelayLoop<Peer, Verifier, Mac>;

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_millis(300);

/// Wiring mock, not authentication: real ed25519 is proven through the `lattice-relay` binary.
fn accept_all(_: &Peer, _: &[u8; 32], _: &[u8; 64]) -> VerifyDecision {
    VerifyDecision::Accept
}

/// Test-only MAC: one constant nonce.
fn mac(_: &[u8]) -> [u8; 32] {
    [9; 32]
}

fn loopback() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

async fn relay(config: RelayServerConfig) -> Relay {
    let engine = RelayServerEngine::new(config, accept_all as Verifier, mac as Mac);
    UdpRelayLoop::bind(loopback(), engine).await.unwrap()
}

async fn send(socket: &UdpSocket, to: SocketAddr, frame: RelayFrame<Peer>) {
    socket.send_to(&frame.encode(), to).await.unwrap();
}

async fn recv(socket: &UdpSocket) -> RelayFrame<Peer> {
    let mut buf = vec![0; 65_535];
    let (len, _) = timeout(REPLY_TIMEOUT, socket.recv_from(&mut buf))
        .await
        .expect("relay reply in time")
        .unwrap();
    RelayFrame::decode(&buf[..len]).unwrap()
}

async fn register(socket: &UdpSocket, relay: SocketAddr, peer: Peer) {
    let register = RelayFrame::Register {
        peer,
        nonce: mac(&[]),
        signature: [0; 64],
    };
    send(socket, relay, register).await;
    assert!(
        matches!(recv(socket).await, RelayFrame::Challenge { .. }),
        "case=challenge"
    );
}

async fn shutdown_after(wait: Duration) {
    sleep(wait).await;
}

#[tokio::test]
async fn the_loop_forwards_between_a_client_and_a_worker() {
    let mut relay = relay(RelayServerConfig::default()).await;
    let addr = relay.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let peers = async move {
        let worker = UdpSocket::bind(loopback()).await.unwrap();
        let client = UdpSocket::bind(loopback()).await.unwrap();
        register(&worker, addr, [1; 32]).await;
        let payload = Bytes::from_static(b"opaque");
        let tag = worker_tag(&[1; 32]);
        send(
            &client,
            addr,
            RelayFrame::ByWorker {
                tag,
                payload: payload.clone(),
            },
        )
        .await;
        let client_addr = client.local_addr().unwrap();
        let delivered = recv(&worker).await;
        assert_eq!(
            delivered,
            RelayFrame::ByClient {
                client: client_addr,
                payload: payload.clone()
            },
            "case=by_client"
        );
        send(
            &worker,
            addr,
            RelayFrame::ByClient {
                client: client_addr,
                payload: payload.clone(),
            },
        )
        .await;
        assert_eq!(
            recv(&client).await,
            RelayFrame::ByWorker { tag, payload },
            "case=by_worker"
        );
        tx.send(()).unwrap();
    };
    let (served, ()) = tokio::join!(relay.run(async { rx.await.unwrap() }), peers);
    assert_eq!(served, Ok(()), "case=clean_shutdown");
    assert_eq!(relay.engine().registration_count(), 1, "case=registered");
}

#[tokio::test]
async fn an_idle_relay_never_wakes() {
    let mut relay = relay(RelayServerConfig::default()).await;
    relay.run(shutdown_after(IDLE)).await.unwrap();
    assert_eq!(relay.wakeups(), 0, "case=rb_12_no_tick");
}

#[tokio::test]
async fn a_registration_wakes_the_loop_once_at_its_expiry() {
    let config = RelayServerConfig {
        registration_ttl: Duration::from_millis(100),
        ..RelayServerConfig::default()
    };
    let mut relay = relay(config).await;
    let addr = relay.local_addr();
    let worker = async move {
        let socket = UdpSocket::bind(loopback()).await.unwrap();
        register(&socket, addr, [3; 32]).await;
        sleep(IDLE).await;
    };
    relay.run(worker).await.unwrap();
    assert_eq!(relay.engine().registration_count(), 0, "case=expired");
    // One wake for the register, one for its expiry, none while idle (RB-11, RB-12).
    assert_eq!(relay.wakeups(), 2, "case=wakeups");
}

#[tokio::test]
async fn a_malformed_datagram_affects_only_itself() {
    let mut relay = relay(RelayServerConfig::default()).await;
    let addr = relay.local_addr();
    let client = async move {
        let socket = UdpSocket::bind(loopback()).await.unwrap();
        socket.send_to(&[0xff, 0x00], addr).await.unwrap();
        register(&socket, addr, [4; 32]).await;
    };
    relay.run(client).await.unwrap();
}

/// Sends garbage to `to` from `FLOOD_THREADS` threads until `limit` passes.
fn flood(to: SocketAddr, limit: Duration) {
    for _ in 0..FLOOD_THREADS {
        std::thread::spawn(move || {
            let socket = std::net::UdpSocket::bind(loopback()).unwrap();
            let end = std::time::Instant::now() + limit;
            while std::time::Instant::now() < end {
                // Err: a full socket buffer drops the datagram, which is what a flood does anyway.
                socket.send_to(&[0xff], to).ok();
            }
        });
    }
}

const FLOOD_THREADS: usize = 4;

#[tokio::test]
async fn a_flood_never_blocks_shutdown_or_expiry() {
    let config = RelayServerConfig {
        registration_ttl: Duration::from_millis(50),
        ..RelayServerConfig::default()
    };
    let mut relay = relay(config).await;
    let addr = relay.local_addr();
    let worker = UdpSocket::bind(loopback()).await.unwrap();
    let register = RelayFrame::Register {
        peer: [5; 32],
        nonce: mac(&[]),
        signature: [0; 64],
    };
    send(&worker, addr, register).await;
    flood(addr, Duration::from_secs(3));
    let started = std::time::Instant::now();
    relay.run(shutdown_after(IDLE)).await.unwrap();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "case=rb_15_shutdown_seen elapsed={elapsed:?}"
    );
    assert_eq!(
        relay.engine().registration_count(),
        0,
        "case=expired_during_flood"
    );
}
