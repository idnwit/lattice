#![expect(missing_docs, reason = "integration test crate")]
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "deterministic test harness failures are test failures"
)]

use bytes::Bytes;
use ed25519_dalek::{Signer as _, SigningKey};
use lattice_hybrid_engine::{HybridConfig, HybridEngine, HybridEntropy};
use lattice_identity::NodeKey;
use lattice_link_contract::{
    Chain, DatagramIo, LinkInput, NodeId, PathKind, PeerLink, PeerState, Transmit,
};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_loopback::{LoopbackIo, LoopbackNetwork};
use lattice_relay_proto::{RelayServerConfig, RelayServerEngine, VerifyDecision};
use lattice_relay_udp::RelayServer;
use lattice_reliable_contract::{
    ReliableConn, ReliableRecvStream, ReliableSendStream, ReliableTransport,
};
use lattice_reliable_quic::{QuicConn, QuicIdentity, ReliableQuic};
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

mod common;

use common::accept_all_proofs;

type Link = LinkHybrid<LoopbackIo>;
type Quic = ReliableQuic<Link>;
type Verifier = fn(&NodeId, &[u8; 32], &[u8; 64]) -> VerifyDecision;
type NonceFill = Box<dyn FnMut(&mut [u8; 32])>;
type TestServer = RelayServer<LoopbackIo, NodeId, Verifier, NonceFill>;

const STEP: Duration = Duration::from_millis(100);

fn endpoint(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn entropy(seed: u8) -> impl FnMut() -> HybridEntropy {
    let mut counter = 0u8;
    move || {
        counter = counter.wrapping_add(1);
        let mut material = [seed; 32];
        material[0] ^= counter;
        HybridEntropy::seeded(
            material,
            u64::from(seed) + 1,
            u32::from(seed) * 1_000 + u32::from(counter),
        )
    }
}

fn identity(seed: u8) -> (QuicIdentity, NodeId) {
    // `QuicIdentity` deliberately accepts a raw signer rather than depending
    // on the Noise crypto brick. Using the same ed25519 seed shape here keeps
    // the QUIC identity exactly equal to the `NodeKey` identity the engine is
    // built from, while preserving that implementation layering.
    let key = SigningKey::from_bytes(&[seed; 32]);
    let node = NodeId::from_bytes(key.verifying_key().to_bytes());
    (
        QuicIdentity::new(node, Arc::new(move |msg| key.sign(msg).to_bytes())),
        node,
    )
}

fn quic(
    network: &mut LoopbackNetwork,
    addr: SocketAddr,
    seed: u8,
    relay: SocketAddr,
) -> (Quic, NodeId) {
    let io = network.bind(addr, 128);
    let engine = HybridEngine::from_key(
        NodeKey::from_seed([seed; 32]),
        HybridConfig { relay },
        entropy(seed),
    );
    let link = LinkHybrid::new(io, engine);
    let (identity, node) = identity(seed);
    let quic = ReliableQuic::with_identity(link, identity, Instant::now())
        .expect("matching deterministic identity");
    (quic, node)
}

fn relay_server(network: &mut LoopbackNetwork, relay: SocketAddr) -> TestServer {
    let mut fill = 0u64;
    let nonce_fill = move |out: &mut [u8; 32]| {
        fill = fill.wrapping_add(1);
        out.fill(0);
        out[..8].copy_from_slice(&fill.to_be_bytes());
    };
    RelayServer::new(
        network.bind(relay, 64),
        RelayServerEngine::with_verifier(
            RelayServerConfig::default(),
            accept_all_proofs as Verifier,
            Box::new(nonce_fill),
        ),
    )
}

fn waker() -> Waker {
    Waker::noop().clone()
}

fn poll_once<F: Future + ?Sized>(future: &mut Pin<Box<F>>) -> Poll<F::Output> {
    let waker = waker();
    let mut cx = Context::from_waker(&waker);
    future.as_mut().poll(&mut cx)
}

struct World {
    network: LoopbackNetwork,
    server: Option<TestServer>,
    server_up: bool,
    tick: u64,
    a: Quic,
    b: Quic,
    a_id: NodeId,
    b_id: NodeId,
}

impl World {
    fn new(relayed: bool, portbase: u16) -> Self {
        let relay = endpoint(portbase);
        let a_addr = endpoint(portbase + 1);
        let b_addr = endpoint(portbase + 2);
        let mut network = LoopbackNetwork::new(512);
        let server = relayed.then(|| relay_server(&mut network, relay));
        let (mut a, a_id) = quic(&mut network, a_addr, 1, relay);
        let (mut b, b_id) = quic(&mut network, b_addr, 2, relay);
        a.handle_link_input(Duration::ZERO, LinkInput::LocalAddrs(vec![a_addr]));
        b.handle_link_input(Duration::ZERO, LinkInput::LocalAddrs(vec![b_addr]));
        a.link_mut().pin(Duration::ZERO, b_id).expect("pin a");
        b.link_mut().pin(Duration::ZERO, a_id).expect("pin b");
        let chain_a = if relayed {
            Chain::relayed(relay)
        } else {
            Chain::direct(b_addr)
        };
        let chain_b = if relayed {
            Chain::relayed(relay)
        } else {
            Chain::direct(a_addr)
        };
        a.link_mut()
            .add_chains(Duration::ZERO, b_id, &[chain_a])
            .expect("chains a");
        b.link_mut()
            .add_chains(Duration::ZERO, a_id, &[chain_b])
            .expect("chains b");
        Self {
            network,
            server,
            server_up: relayed,
            tick: 0,
            a,
            b,
            a_id,
            b_id,
        }
    }

    fn now(&self) -> Duration {
        Duration::from_millis(self.tick * STEP.as_millis() as u64)
    }

    fn round(&mut self) {
        let now = self.now();
        for _ in 0..4 {
            self.a.drive(now);
            self.b.drive(now);
            self.network.pump();
            if self.server_up
                && let Some(server) = self.server.as_mut()
            {
                server.pump(now).expect("relay pump");
            }
            self.network.pump();
            self.a.handle_link_input(now, LinkInput::IoReady);
            self.b.handle_link_input(now, LinkInput::IoReady);
            self.network.pump();
        }
        self.a.drive(now);
        self.b.drive(now);
    }

    fn advance(&mut self, steps: u64) {
        for _ in 0..steps {
            self.tick = self.tick.saturating_add(1);
            self.round();
        }
    }

    fn advance_until(&mut self, max_steps: u64, mut ready: impl FnMut(&Self) -> bool) -> bool {
        for _ in 0..max_steps {
            if ready(self) {
                return true;
            }
            self.advance(1);
        }
        ready(self)
    }

    fn run<F: Future>(&mut self, future: F, max_steps: u64) -> F::Output {
        let mut future = Box::pin(future);
        for _ in 0..max_steps {
            if let Poll::Ready(value) = poll_once(&mut future) {
                return value;
            }
            self.advance(1);
        }
        if let Poll::Ready(value) = poll_once(&mut future) {
            return value;
        }
        panic!("future did not complete");
    }

    fn wait_link_up(&mut self, path: PathKind) {
        let ready = self.advance_until(80, |world| {
            world.a.link().path(world.b_id) == Some(path)
                && world.b.link().path(world.a_id) == Some(path)
                && world.a.link().state(world.b_id) == Some(PeerState::Up)
                && world.b.link().state(world.a_id) == Some(PeerState::Up)
        });
        assert!(ready, "case=link_up_{path:?}");
    }

    fn kill_relay(&mut self) {
        self.server_up = false;
        // Exercise the reliable transport's public network-change facade; the
        // command reaches the real hybrid link on the next owner drive.
        self.a.handle().network_changed();
        self.b.handle().network_changed();
    }
}

fn connect_pair(world: &mut World) -> (QuicConn, QuicConn) {
    let ha = world.a.handle();
    let hb = world.b.handle();
    let peer = world.b_id;
    let conn_a = world
        .run(ha.connect(peer), 100)
        .expect("QUIC connect over hybrid");
    let (accepted, conn_b) = world.run(hb.accept(), 20).expect("QUIC accept over hybrid");
    assert_eq!(accepted, world.a_id, "case=accept_peer");
    assert_eq!(conn_a.remote_id(), world.b_id, "case=connect_peer");
    (conn_a, conn_b)
}

fn write_and_read(
    world: &mut World,
    send: &mut lattice_reliable_quic::QuicSendStream,
    recv: &mut lattice_reliable_quic::QuicRecvStream,
    bytes: &[u8],
) {
    world.run(send.write_all(bytes), 40).expect("write");
    let mut got = vec![0; bytes.len()];
    let mut filled = 0;
    while filled < bytes.len() {
        let n = world
            .run(recv.read(&mut got[filled..]), 40)
            .expect("read")
            .expect("stream still open");
        assert!(n > 0, "case=read_progress");
        filled += n;
    }
    assert_eq!(got, bytes, "case=payload_bytes");
}

/// Fills one loopback endpoint inbox with unattributed junk. The next pump
/// then necessarily drops datagrams addressed to that endpoint because its
/// bounded inbox is full; this is deterministic UDP loss without changing the
/// loopback implementation under test.
fn fill_inbox(world: &mut World, target: SocketAddr, source: SocketAddr) {
    let mut io = world.network.bind(source, 1);
    for _ in 0..140 {
        io.try_send(&Transmit::new(target, Bytes::from_static(&[0])))
            .expect("junk send");
    }
    world.network.pump();
}

#[test]
fn direct_authenticated_hybrid_link_carries_quic_echo_and_large_payload() {
    let mut world = World::new(false, 11_000);
    // Deliberately dial before the Noise session is confirmed. The first QUIC
    // connectivity datagrams are ordinary UDP loss at the real link, and QUIC
    // must retransmit them rather than wedging the handshake.
    let ha = world.a.handle();
    let dial_early = ha.connect(world.b_id);
    let mut dial_early = Box::pin(dial_early);
    assert!(poll_once(&mut dial_early).is_pending(), "case=dial_starts");
    world.advance(4);
    assert_eq!(
        world.a.link().state(world.b_id),
        Some(PeerState::Up),
        "case=noise_up"
    );
    let conn_a = loop {
        if let Poll::Ready(result) = poll_once(&mut dial_early) {
            break result.expect("connect after dropped initial flight");
        }
        world.advance(1);
        if world.tick > 100 {
            panic!("QUIC handshake did not retransmit over hybrid");
        }
    };
    let hb = world.b.handle();
    let (_peer, conn_b) = world.run(hb.accept(), 20).expect("accept");

    let (mut a_send, mut a_recv) = world.run(conn_a.open_bi(), 20).expect("open");
    world
        .run(a_send.write_all(b"hello hybrid"), 20)
        .expect("write_ab");
    let (mut b_send, mut b_recv) = world.run(conn_b.accept_bi(), 20).expect("accept_bi");
    let mut buf = [0; 64];
    let n = world
        .run(b_recv.read(&mut buf), 20)
        .expect("read_ab")
        .expect("some_ab");
    assert_eq!(&buf[..n], b"hello hybrid", "case=echo_ab");
    world
        .run(b_send.write_all(b"hello quic"), 20)
        .expect("write_ba");
    let n = world
        .run(a_recv.read(&mut buf), 20)
        .expect("read_ba")
        .expect("some_ba");
    assert_eq!(&buf[..n], b"hello quic", "case=echo_ba");

    // Fill B's bounded inbox, then send reliable stream bytes. The first
    // connectivity datagram flight is necessarily dropped by the loopback
    // network; reordered delivery is not supported by the FIFO harness, but
    // QUIC retransmission must still make the bytes arrive exactly once.
    fill_inbox(&mut world, endpoint(11_002), endpoint(11_003));
    write_and_read(&mut world, &mut a_send, &mut b_recv, b"lost-first-flight");

    // Exceed one datagram many times over. End-to-end delivery is also the
    // payload-contract proof: every emitted QUIC datagram must already have
    // the fixed first bit set and fit MAX_DATAGRAM, or the real hybrid link
    // silently drops it and this large reliable transfer cannot complete.
    let large = vec![0x5a; 32 * 1024];
    write_and_read(&mut world, &mut a_send, &mut b_recv, &large);
}

#[test]
fn relayed_authenticated_hybrid_link_carries_quic_handshake_and_echo() {
    let mut world = World::new(true, 11_100);
    world.wait_link_up(PathKind::Relayed);
    let (conn_a, conn_b) = connect_pair(&mut world);
    assert_eq!(
        world.a.link().path(world.b_id),
        Some(PathKind::Relayed),
        "case=still_relayed_after_handshake"
    );

    let (mut a_send, mut a_recv) = world.run(conn_a.open_bi(), 20).expect("open");
    world.run(a_send.write_all(b"relay"), 20).expect("write");
    let (mut b_send, mut b_recv) = world.run(conn_b.accept_bi(), 20).expect("accept_bi");
    let mut buf = [0; 16];
    let n = world
        .run(b_recv.read(&mut buf), 20)
        .expect("read")
        .expect("some");
    assert_eq!(&buf[..n], b"relay", "case=relay_ab");
    world
        .run(b_send.write_all(b"back"), 20)
        .expect("write_back");
    let n = world
        .run(a_recv.read(&mut buf), 20)
        .expect("read_back")
        .expect("some_back");
    assert_eq!(&buf[..n], b"back", "case=relay_ba");
}

#[test]
fn quic_connection_and_streams_survive_relay_to_direct_path_switch() {
    let mut world = World::new(true, 11_200);
    world.wait_link_up(PathKind::Relayed);
    let (conn_a, conn_b) = connect_pair(&mut world);
    let (mut a_send, mut a_recv) = world.run(conn_a.open_bi(), 20).expect("open");
    world
        .run(a_send.write_all(b"before-switch"), 20)
        .expect("write_before");
    let (mut b_send, mut b_recv) = world.run(conn_b.accept_bi(), 20).expect("accept_bi");
    let mut buf = [0; 64];
    let n = world
        .run(b_recv.read(&mut buf), 20)
        .expect("read_before")
        .expect("some_before");
    assert_eq!(&buf[..n], b"before-switch", "case=before_switch");

    // Let addr-exchange and punching prove direct candidates while the QUIC
    // connection is live, then remove the relay. Connectivity may switch paths
    // underneath the stable peer-attributed QUIC virtual addresses.
    world.advance(20);
    world.kill_relay();
    let direct = world.advance_until(180, |world| {
        world.a.link().path(world.b_id) == Some(PathKind::Direct)
            && world.b.link().path(world.a_id) == Some(PathKind::Direct)
    });
    assert!(direct, "case=direct_switch");
    assert_eq!(
        conn_a.remote_id(),
        world.b_id,
        "case=same_connection_handle_a"
    );
    assert_eq!(
        conn_b.remote_id(),
        world.a_id,
        "case=same_connection_handle_b"
    );

    // These are the same stream halves created while relayed. If connectivity
    // path switching tore down or replaced the QUIC connection, these writes
    // and reads fail instead of echoing.
    world
        .run(a_send.write_all(b"after-switch"), 60)
        .expect("write_after");
    let n = world
        .run(b_recv.read(&mut buf), 60)
        .expect("read_after")
        .expect("some_after");
    assert_eq!(&buf[..n], b"after-switch", "case=after_switch_ab");
    world
        .run(b_send.write_all(b"direct-back"), 60)
        .expect("write_direct_back");
    let n = world
        .run(a_recv.read(&mut buf), 60)
        .expect("read_direct_back")
        .expect("some_direct_back");
    assert_eq!(&buf[..n], b"direct-back", "case=after_switch_ba");
}

// CX-42, RL-7, RL-26: unpinning a peer closes both the Noise control session
// and the active QUIC connection over the real hybrid link, and does not re-dial.
#[test]
fn unpin_closes_hybrid_control_session_and_quic_connection() {
    let mut world = World::new(false, 11_300);
    world.wait_link_up(PathKind::Direct);
    let (conn_a, conn_b) = connect_pair(&mut world);
    let (mut a_send, mut a_recv) = world.run(conn_a.open_bi(), 20).expect("open");
    world.run(a_send.write_all(b"live"), 20).expect("write");
    let (_b_send, mut b_recv) = world.run(conn_b.accept_bi(), 20).expect("accept_bi");
    let mut buf = [0; 16];
    let n = world
        .run(b_recv.read(&mut buf), 20)
        .expect("read")
        .expect("some");
    assert_eq!(&buf[..n], b"live", "case=live_before_unpin");

    let mut pending_read = Box::pin(a_recv.read(&mut buf));
    assert!(
        poll_once(&mut pending_read).is_pending(),
        "case=read_waiting"
    );

    let now = world.now();
    world.a.link_mut().unpin(now, world.b_id);
    world.a.drive(now);
    assert!(!world.a.link().is_pinned(world.b_id), "case=unpinned");
    assert_eq!(
        world.a.link().state(world.b_id),
        Some(PeerState::Lost),
        "case=control_session_closed"
    );
    assert_eq!(
        poll_once(&mut pending_read),
        Poll::Ready(Err(lattice_reliable_contract::ReliableError::Closed)),
        "case=quic_stream_closed"
    );
    let open_after = world.run(conn_a.open_bi(), 4);
    assert!(
        matches!(
            open_after,
            Err(lattice_reliable_contract::ReliableError::Closed)
        ),
        "case=quic_conn_closed"
    );

    // Advance past REDIAL_INTERVAL; no new QUIC connection is dialed or accepted.
    let hb = world.b.handle();
    let mut accept_next = Box::pin(hb.accept());
    for _ in 0..20 {
        world.advance(1);
        assert!(poll_once(&mut accept_next).is_pending(), "case=no_redial");
    }
}
