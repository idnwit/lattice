//! The UDP relay event loop on loopback sockets: forwarding, idle quiet, and expiry wakeups
//! (docs/specs/operations/04-relay.md RB-11 to RB-13).

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test failures are explicit harness failures"
)]

use bytes::Bytes;
use lattice_relay_proto::{
    DiscoveryResult, RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision,
};
use lattice_relay_udp::UdpRelayLoop;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;
use tokio::time::{sleep, timeout};

type Peer = [u8; 32];
type Verifier = fn(&Peer, &[u8; 32], &[u8; 64]) -> VerifyDecision;
type Fill = Box<dyn FnMut(&mut [u8; 32]) + Send>;
type Relay = UdpRelayLoop<Peer, Verifier, Fill>;

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
const IDLE: Duration = Duration::from_millis(300);

/// Wiring mock, not authentication: real ed25519 is proven through the `lattice-relay` binary.
fn accept_all(_: &Peer, _: &[u8; 32], _: &[u8; 64]) -> VerifyDecision {
    VerifyDecision::Accept
}

fn loopback() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)
}

async fn relay(config: RelayServerConfig) -> Relay {
    let mut next = 0u64;
    let fill: Fill = Box::new(move |out: &mut [u8; 32]| {
        next = next.wrapping_add(1);
        out.fill(0);
        out[..8].copy_from_slice(&next.to_be_bytes());
    });
    let engine = RelayServerEngine::with_verifier(config, accept_all as Verifier, fill);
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

async fn register(socket: &UdpSocket, relay: SocketAddr, peer: Peer) -> u32 {
    send(socket, relay, RelayFrame::ConnectHello { peer }).await;
    let RelayFrame::ConnectChallenge { nonce } = recv(socket).await else {
        panic!("expected a challenge");
    };
    let signature = [0; 64];
    send(
        socket,
        relay,
        RelayFrame::ConnectProof {
            peer,
            nonce,
            signature,
        },
    )
    .await;
    let RelayFrame::ConnectAccept { conn_id, .. } = recv(socket).await else {
        panic!("expected an accept");
    };
    conn_id
}

async fn shutdown_after(wait: Duration) {
    sleep(wait).await;
}

#[tokio::test]
async fn the_loop_forwards_between_two_registered_peers() {
    let mut relay = relay(RelayServerConfig::default()).await;
    let addr = relay.local_addr();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let peers = async move {
        let a = UdpSocket::bind(loopback()).await.unwrap();
        let b = UdpSocket::bind(loopback()).await.unwrap();
        let a_id = register(&a, addr, [1; 32]).await;
        let b_id = register(&b, addr, [2; 32]).await;
        send(&a, addr, RelayFrame::Discover { target: [2; 32] }).await;
        let found = recv(&a).await;
        assert_eq!(
            found,
            RelayFrame::Discovery {
                target: [2; 32],
                result: DiscoveryResult::Found { conn_id: b_id }
            },
            "case=discovery"
        );
        let payload = Bytes::from_static(b"opaque");
        send(
            &a,
            addr,
            RelayFrame::Forward {
                dest_conn_id: b_id,
                payload: payload.clone(),
            },
        )
        .await;
        let delivered = recv(&b).await;
        assert_eq!(
            delivered,
            RelayFrame::Deliver {
                source_conn_id: a_id,
                payload
            },
            "case=deliver"
        );
        tx.send(()).unwrap();
    };
    let (served, ()) = tokio::join!(relay.run(async { rx.await.unwrap() }), peers);
    assert_eq!(served, Ok(()), "case=clean_shutdown");
    assert_eq!(relay.engine().registration_count(), 2, "case=registered");
}

#[tokio::test]
async fn an_idle_relay_never_wakes() {
    let mut relay = relay(RelayServerConfig::default()).await;
    relay.run(shutdown_after(IDLE)).await.unwrap();
    assert_eq!(relay.wakeups(), 0, "case=rb_12_no_tick");
}

#[tokio::test]
async fn a_pending_challenge_wakes_the_loop_once_at_its_expiry() {
    let config = RelayServerConfig {
        challenge_ttl: Duration::from_millis(100),
        ..RelayServerConfig::default()
    };
    let mut relay = relay(config).await;
    let addr = relay.local_addr();
    let client = async move {
        let socket = UdpSocket::bind(loopback()).await.unwrap();
        send(&socket, addr, RelayFrame::ConnectHello { peer: [3; 32] }).await;
        assert!(matches!(
            recv(&socket).await,
            RelayFrame::ConnectChallenge { .. }
        ));
        sleep(IDLE).await;
    };
    relay.run(client).await.unwrap();
    assert_eq!(relay.engine().pending_challenge_count(), 0, "case=expired");
    // One wake for the hello, one for the challenge expiry, none while idle (RB-11, RB-12).
    assert_eq!(relay.wakeups(), 2, "case=wakeups");
}

#[tokio::test]
async fn a_malformed_datagram_affects_only_itself() {
    let mut relay = relay(RelayServerConfig::default()).await;
    let addr = relay.local_addr();
    let client = async move {
        let socket = UdpSocket::bind(loopback()).await.unwrap();
        socket.send_to(&[0xff, 0x00], addr).await.unwrap();
        send(&socket, addr, RelayFrame::ConnectHello { peer: [4; 32] }).await;
        assert!(
            matches!(recv(&socket).await, RelayFrame::ConnectChallenge { .. }),
            "case=rb_13_next_request_served"
        );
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
        challenge_ttl: Duration::from_millis(50),
        ..RelayServerConfig::default()
    };
    let mut relay = relay(config).await;
    let addr = relay.local_addr();
    let hello = UdpSocket::bind(loopback()).await.unwrap();
    send(&hello, addr, RelayFrame::ConnectHello { peer: [5; 32] }).await;
    flood(addr, Duration::from_secs(3));
    let started = std::time::Instant::now();
    relay.run(shutdown_after(IDLE)).await.unwrap();
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "case=rb_15_shutdown_seen elapsed={elapsed:?}"
    );
    assert_eq!(
        relay.engine().pending_challenge_count(),
        0,
        "case=expired_during_flood"
    );
}
