//! End-to-end wiring proof: loopback datagram links and two hybrid links.
//!
//! The direct tests below use real `NodeKey` identities, real Noise_IK
//! handshakes and real payload gating. Relay-server composition is covered by
//! `relay_wiring.rs`; multi-hop relayed hybrid delivery is a phase-1 engine
//! test concern rather than this wiring proof.

use lattice_hybrid_engine::{
    HybridConfig, HybridEngine, HybridEntropy, MAX_CONTROL_DATAGRAM, PAYLOAD_BIT,
};
use lattice_identity::NodeKey;
use lattice_link_contract::{
    Chain, DatagramIo, LinkInput, LinkOutput, MAX_DATAGRAM, NodeId, PathKind, PeerLink, PeerState,
    Transmit,
};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_loopback::LoopbackNetwork;
use lattice_relay_proto::{RelayServerConfig, RelayServerEngine};
use lattice_relay_udp::RelayServer;
use lattice_reliable_contract::ReliableTransport;
use lattice_reliable_quic::ReliableQuic;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

mod common;

use common::accept_all_proofs;

fn endpoint(port: u16) -> SocketAddr {
    const {
        assert!(MAX_CONTROL_DATAGRAM > 0);
    }
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

/// CX-44-valid node ids derived offline from `NodeKey::from_seed([seed; 32])`.
/// The hex constants avoid making crypto a dependency of this wiring crate.
#[expect(
    clippy::expect_used,
    reason = "test helper: fixed hex constants are valid node ids"
)]
fn node(seed: u8) -> NodeId {
    let hex = match seed {
        1 => "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c",
        2 => "8139770ea87d175f56a35466c34c7ecccb8d8a91b4ee37a25df60f5b8fc9b394",
        3 => "ed4928c628d1c2c6eae90338905995612959273a5c63f93636c14614ac8737d1",
        _ => "ca93ac1705187071d67b83c7ff0efe8108e8ec4530575d7726879333dbdabe7c",
    };
    NodeId::from_hex(hex).expect("valid node id")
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

fn link(
    network: &mut LoopbackNetwork,
    addr: SocketAddr,
    seed: u8,
    relay: SocketAddr,
) -> LinkHybrid<lattice_link_loopback::LoopbackIo> {
    let io = network.bind(addr, 64);
    LinkHybrid::new(
        io,
        HybridEngine::from_key(
            NodeKey::from_seed([seed; 32]),
            HybridConfig { relay },
            entropy(seed),
        ),
    )
}

fn drive<D: DatagramIo + Send>(
    network: &mut LoopbackNetwork,
    a: &mut LinkHybrid<D>,
    b: &mut LinkHybrid<D>,
) {
    for round in 0..10 {
        let _ = round;
        network.pump();
        a.handle(Duration::ZERO, LinkInput::IoReady);
        b.handle(Duration::ZERO, LinkInput::IoReady);
    }
    network.pump();
    a.handle(Duration::ZERO, LinkInput::IoReady);
    b.handle(Duration::ZERO, LinkInput::IoReady);
}

fn drain_datagrams<D: DatagramIo + Send>(link: &mut LinkHybrid<D>) -> Vec<(NodeId, bytes::Bytes)> {
    let mut out = Vec::new();
    while let Some(output) = link.poll_output() {
        if let LinkOutput::Datagram { peer, bytes } = output {
            out.push((peer, bytes));
        }
    }
    out
}

fn payload(byte: u8) -> Vec<u8> {
    vec![PAYLOAD_BIT, byte]
}

#[test]
fn direct_loopback_links_authenticate_and_deliver_peer_datagrams() {
    let relay_addr = endpoint(10_000);
    let a_addr = endpoint(10_001);
    let b_addr = endpoint(10_002);
    let a_node = node(1);
    let b_node = node(2);

    let mut network = LoopbackNetwork::new(128);
    let mut a = link(&mut network, a_addr, 1, relay_addr);
    let mut b = link(&mut network, b_addr, 2, relay_addr);

    a.pin(Duration::ZERO, b_node).expect("pin a");
    a.add_chains(Duration::ZERO, b_node, &[Chain::direct(b_addr)])
        .expect("chains a");
    b.pin(Duration::ZERO, a_node).expect("pin b");
    b.add_chains(Duration::ZERO, a_node, &[Chain::direct(a_addr)])
        .expect("chains b");

    assert_eq!(
        a.state(b_node),
        Some(PeerState::Connecting),
        "case=a_connecting"
    );
    // Before selection — no up chain yet — there is no path to report.
    assert_eq!(a.path(b_node), None, "case=a_path_preselection");

    // Payload offered before confirmation is ordinary UDP loss (CX-33).
    a.send(Duration::ZERO, b_node, &payload(1));
    drive(&mut network, &mut a, &mut b);
    assert!(
        drain_datagrams(&mut b).is_empty(),
        "case=preconfirm_dropped"
    );
    assert_eq!(a.state(b_node), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_node), Some(PeerState::Up), "case=b_up");
    assert_eq!(a.path(b_node), Some(PathKind::Direct), "case=a_path");
    assert_eq!(b.path(a_node), Some(PathKind::Direct), "case=b_path");

    a.send(Duration::ZERO, b_node, &payload(2));
    network.pump();
    b.handle(Duration::ZERO, LinkInput::IoReady);
    let delivered = drain_datagrams(&mut b);
    assert_eq!(delivered.len(), 1, "case=one_datagram");
    assert_eq!(delivered[0].0, a_node, "case=peer");
    assert_eq!(delivered[0].1.as_ref(), payload(2), "case=payload");

    // CX-52 is enforced outbound: the fixed payload bit must already be set.
    b.send(Duration::ZERO, a_node, &[0x01, 2]);
    network.pump();
    a.handle(Duration::ZERO, LinkInput::IoReady);
    assert!(drain_datagrams(&mut a).is_empty(), "case=bit_enforced");
}

#[test]
fn send_drops_silently_and_remove_peer_keeps_pin() {
    let relay_addr = endpoint(10_100);
    let a_addr = endpoint(10_101);
    let b_addr = endpoint(10_102);
    let a_node = node(1);
    let b_node = node(2);
    let unknown = node(3);

    let mut network = LoopbackNetwork::new(128);
    let mut a = link(&mut network, a_addr, 1, relay_addr);
    let mut b = link(&mut network, b_addr, 2, relay_addr);
    b.pin(Duration::ZERO, a_node).expect("pin b");
    b.add_chains(Duration::ZERO, a_node, &[Chain::direct(a_addr)])
        .expect("chains b");

    a.send(Duration::ZERO, unknown, &payload(1));
    a.send(Duration::ZERO, b_node, &payload(2));
    a.pin(Duration::ZERO, b_node).expect("pin a");
    a.send(Duration::ZERO, b_node, &payload(3));
    a.add_chains(Duration::ZERO, b_node, &[Chain::direct(b_addr)])
        .expect("chains a");
    let oversize = vec![PAYLOAD_BIT; MAX_DATAGRAM + 1];
    a.send(Duration::ZERO, b_node, &oversize);
    network.pump();
    b.handle(Duration::ZERO, LinkInput::IoReady);
    assert!(
        drain_datagrams(&mut b).is_empty(),
        "case=all_dropped_silently"
    );

    // Let the first Noise session finish before removing A's runtime state;
    // otherwise the still-half-open opposite initiation correctly wins the
    // simultaneous-initiation tie-break and no response is due yet.
    drive(&mut network, &mut a, &mut b);
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}

    a.remove_peer(Duration::ZERO, b_node);
    assert_eq!(a.state(b_node), None, "case=state_dropped");
    assert_eq!(a.path(b_node), None, "case=path_dropped");
    a.add_chains(Duration::ZERO, b_node, &[Chain::direct(b_addr)])
        .expect("chains again");
    assert_eq!(
        a.state(b_node),
        Some(PeerState::Connecting),
        "case=pin_persisted"
    );

    drive(&mut network, &mut a, &mut b);
    assert_eq!(a.state(b_node), Some(PeerState::Up), "case=a_reup");
    assert_eq!(b.state(a_node), Some(PeerState::Up), "case=b_still_up");
    a.send(Duration::ZERO, b_node, &payload(9));
    network.pump();
    b.handle(Duration::ZERO, LinkInput::IoReady);
    let delivered = drain_datagrams(&mut b);
    assert_eq!(delivered.len(), 1, "case=delivered");
    assert_eq!(delivered[0].1.as_ref(), payload(9), "case=payload");
}

#[test]
fn payload_from_unknown_endpoints_is_not_attributed() {
    let relay_addr = endpoint(10_200);
    let victim_addr = endpoint(10_202);
    let attacker_addr = endpoint(10_203);
    let victim_seed = 1;
    let attacker_node = node(2);

    let mut network = LoopbackNetwork::new(32);
    let mut victim = link(&mut network, victim_addr, victim_seed, relay_addr);
    victim.pin(Duration::ZERO, attacker_node).expect("pin");
    victim
        .add_chains(
            Duration::ZERO,
            attacker_node,
            &[Chain::direct(endpoint(10_299))],
        )
        .expect("chains");
    while victim.poll_output().is_some() {}

    let mut attacker_io = network.bind(attacker_addr, 8);
    attacker_io
        .try_send(&Transmit::new(
            victim_addr,
            bytes::Bytes::from_static(&[PAYLOAD_BIT, 1]),
        ))
        .expect("attacker send");
    network.pump();
    victim.handle(Duration::ZERO, LinkInput::IoReady);
    assert!(
        victim
            .poll_output()
            .is_none_or(|output| !matches!(output, LinkOutput::Datagram { .. })),
        "case=unattributed_dropped"
    );
}

#[test]
fn reliable_quic_composes_over_hybrid_loopback_link() {
    let relay_addr = endpoint(10_300);
    let a_addr = endpoint(10_301);
    let a_node = node(3);

    let mut network = LoopbackNetwork::new(8);
    let a_io = network.bind(a_addr, 8);
    let engine = HybridEngine::from_key(
        NodeKey::from_seed([3; 32]),
        HybridConfig { relay: relay_addr },
        entropy(3),
    );
    let link = LinkHybrid::new(a_io, engine);
    let key = NodeKey::from_seed([3; 32]);
    let identity = lattice_reliable_quic::QuicIdentity::new(
        key.node_id(),
        std::sync::Arc::new(move |msg| key.sign(msg)),
    );
    let reliable = ReliableQuic::with_identity(link, identity, std::time::Instant::now())
        .expect("identity matches the link node");

    assert_eq!(reliable.local_id(), a_node, "case=local_id");

    let mut link = reliable.into_link();
    let peer = node(4);
    link.pin(Duration::ZERO, peer).expect("pin valid peer");
    link.handle(Duration::ZERO, LinkInput::IoReady);
}

/// Cross-wiring proof of phase 2b: two hybrid links that know only each
/// other's relayed chain bootstrap through the loopback relay server,
/// exchange chains inside the authenticated session, punch through with the
/// encrypted ping, and migrate the selected path to direct — all through the
/// real `PeerLink` wiring surface.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "test arranges a phased network timeline"
)]
fn relayed_pair_learns_direct_candidates_and_migrates_to_direct() {
    type Server = RelayServer<
        lattice_link_loopback::LoopbackIo,
        NodeId,
        fn(&NodeId, &[u8; 32], &[u8; 64]) -> lattice_relay_proto::VerifyDecision,
        Box<dyn FnMut(&mut [u8; 32])>,
    >;
    let relay_addr = endpoint(10_400);
    let a_addr = endpoint(10_401);
    let b_addr = endpoint(10_402);
    let a_node = node(1);
    let b_node = node(2);

    let mut network = LoopbackNetwork::new(128);
    let mut fill = 0u64;
    let nonce_fill = move |out: &mut [u8; 32]| {
        fill = fill.wrapping_add(1);
        out.fill(0);
        out[..8].copy_from_slice(&fill.to_be_bytes());
    };
    let mut server: Server = RelayServer::new(
        network.bind(relay_addr, 16),
        RelayServerEngine::with_verifier(
            RelayServerConfig::default(),
            accept_all_proofs
                as fn(&NodeId, &[u8; 32], &[u8; 64]) -> lattice_relay_proto::VerifyDecision,
            Box::new(nonce_fill),
        ),
    );
    let mut a = link(&mut network, a_addr, 1, relay_addr);
    let mut b = link(&mut network, b_addr, 2, relay_addr);

    // Only relayed chains are installed: direct endpoints enter exclusively
    // through authenticated addr-exchange.
    a.pin(Duration::ZERO, b_node).expect("pin a");
    a.add_chains(Duration::ZERO, b_node, &[Chain::relayed(relay_addr)])
        .expect("chains a");
    b.pin(Duration::ZERO, a_node).expect("pin b");
    b.add_chains(Duration::ZERO, a_node, &[Chain::relayed(relay_addr)])
        .expect("chains b");

    // Deterministic monotonic time drive in 100 ms steps. Each step pumps
    // client outputs into the network, lets the relay server answer, and
    // feeds inputs back until the wiring settles.
    let mut step = 0u64;
    let mut server_up = true;
    let drive_steps = |network: &mut LoopbackNetwork,
                       server: &mut Server,
                       a: &mut LinkHybrid<lattice_link_loopback::LoopbackIo>,
                       b: &mut LinkHybrid<lattice_link_loopback::LoopbackIo>,
                       steps: u64,
                       step: &mut u64,
                       server_up: &mut bool| {
        for _ in 0..steps {
            let t = Duration::from_millis(*step * 100);
            *step += 1;
            let server_up = *server_up;
            for _ in 0..3 {
                a.handle(t, LinkInput::Timer);
                b.handle(t, LinkInput::Timer);
                network.pump();
                if server_up {
                    server.pump(t).expect("server pump");
                }
                network.pump();
                a.handle(t, LinkInput::IoReady);
                b.handle(t, LinkInput::IoReady);
                network.pump();
            }
        }
    };

    drive_steps(
        &mut network,
        &mut server,
        &mut a,
        &mut b,
        40,
        &mut step,
        &mut server_up,
    );
    assert_eq!(a.state(b_node), Some(PeerState::Up), "case=a_up_relayed");
    assert_eq!(b.state(a_node), Some(PeerState::Up), "case=b_up_relayed");
    assert_eq!(a.path(b_node), Some(PathKind::Relayed), "case=a_relayed");

    // Payload flows while relayed; the exchange and punching proceed on the
    // same wire. Keep driving so the direct candidates learned through
    // addr-exchange are punched and proven up before the relay dies.
    a.send(Duration::ZERO, b_node, &payload(5));
    drive_steps(
        &mut network,
        &mut server,
        &mut a,
        &mut b,
        40,
        &mut step,
        &mut server_up,
    );
    let datagrams = drain_datagrams(&mut b);
    assert!(
        datagrams
            .iter()
            .any(|(peer, bytes)| *peer == a_node && bytes.as_ref() == payload(5)),
        "case=payload_flows"
    );

    // The relay dies and the network changes: re-registration never
    // completes, so the relayed chain is never usable again. Initiation
    // fails over to the runtime-learned direct chain, and the re-established
    // session migrates the selected path to direct (CX-23, CX-47).
    server_up = false;
    let now = Duration::from_millis(step * 100);
    a.handle(now, LinkInput::NetworkChanged);
    b.handle(now, LinkInput::NetworkChanged);
    drive_steps(
        &mut network,
        &mut server,
        &mut a,
        &mut b,
        90,
        &mut step,
        &mut server_up,
    );
    assert_eq!(a.state(b_node), Some(PeerState::Up), "case=a_up_direct");
    assert_eq!(b.state(a_node), Some(PeerState::Up), "case=b_up_direct");
    assert_eq!(a.path(b_node), Some(PathKind::Direct), "case=a_direct");
    assert_eq!(b.path(a_node), Some(PathKind::Direct), "case=b_direct");

    a.send(Duration::ZERO, b_node, &payload(6));
    drive_steps(
        &mut network,
        &mut server,
        &mut a,
        &mut b,
        5,
        &mut step,
        &mut server_up,
    );
    let datagrams = drain_datagrams(&mut b);
    assert!(
        datagrams
            .iter()
            .any(|(peer, bytes)| *peer == a_node && bytes.as_ref() == payload(6)),
        "case=direct_payload"
    );
}

/// Receive-failing stub link: `try_recv` always errors, `try_send` succeeds.
#[derive(Debug)]
struct BrokenRecvIo {
    local: SocketAddr,
    recv_errors: u32,
}

impl DatagramIo for BrokenRecvIo {
    fn local_addr(&self) -> SocketAddr {
        self.local
    }

    fn try_recv(
        &mut self,
    ) -> Result<Option<lattice_link_contract::DatagramEvent>, lattice_link_contract::LinkIoError>
    {
        self.recv_errors = self.recv_errors.saturating_add(1);
        Err(lattice_link_contract::LinkIoError::Io("broken recv".into()))
    }

    fn try_send(
        &mut self,
        _transmit: &Transmit,
    ) -> Result<lattice_link_contract::SendOutcome, lattice_link_contract::LinkIoError> {
        Ok(lattice_link_contract::SendOutcome::Sent)
    }
}

#[test]
fn persistent_recv_errors_surface_as_error_outputs() {
    let relay = endpoint(7_690);
    let io = BrokenRecvIo {
        local: endpoint(7_691),
        recv_errors: 0,
    };
    let engine = HybridEngine::from_key(
        NodeKey::from_seed([1; 32]),
        HybridConfig { relay },
        entropy(1),
    );
    let mut link = LinkHybrid::new(io, engine);
    // Transient streaks stay quiet: the first two pumps surface nothing.
    for _ in 0..2 {
        link.handle(Duration::ZERO, LinkInput::IoReady);
        assert!(
            !matches!(link.poll_output(), Some(LinkOutput::Error { .. })),
            "case=transient_quiet"
        );
    }
    // From the third consecutive failure on the persistent error is
    // surfaced instead of silently breaking the receive loop.
    link.handle(Duration::ZERO, LinkInput::IoReady);
    let mut errors = 0;
    while let Some(output) = link.poll_output() {
        if matches!(output, LinkOutput::Error { .. }) {
            errors += 1;
        }
    }
    assert!(errors >= 1, "case=persistent_surfaced/{errors}");
}
