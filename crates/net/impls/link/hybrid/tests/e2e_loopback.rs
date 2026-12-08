//! End-to-end wiring proof: loopback datagram links, a relay server, and two hybrid links.

use lattice_hybrid_engine::{HybridConfig, HybridEngine};
use lattice_link_contract::{Contact, LinkInput, LinkOutput, NodeId, PeerLink};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_loopback::LoopbackNetwork;
use lattice_relay::RelayServerEngine;
use lattice_relay_udp::RelayServer;
use lattice_reliable_contract::ReliableTransport;
use lattice_reliable_quic::ReliableQuic;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

fn endpoint(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

fn node(byte: u8) -> NodeId {
    NodeId::from_bytes([byte; 32])
}

#[test]
fn relayed_loopback_links_deliver_peer_datagrams() {
    let relay_addr = endpoint(10_000);
    let a_addr = endpoint(10_001);
    let b_addr = endpoint(10_002);
    let a_node = node(1);
    let b_node = node(2);

    let mut network = LoopbackNetwork::new(64);
    let relay_io = network.bind(relay_addr, 64);
    let a_io = network.bind(a_addr, 64);
    let b_io = network.bind(b_addr, 64);
    let mut relay = RelayServer::new(relay_io, RelayServerEngine::<NodeId>::new());

    let config = HybridConfig { relay: relay_addr };
    let mut a = LinkHybrid::new(a_io, HybridEngine::new(a_node, config));
    let mut b = LinkHybrid::new(b_io, HybridEngine::new(b_node, config));

    let call = a
        .open(Duration::ZERO, 0, b_node, Contact::Auto)
        .expect("open a to b");
    assert_eq!(call.get(), 1, "case=first_call");
    network.pump();
    relay.pump().expect("relay accepts a registration");

    b.open(Duration::ZERO, 0, a_node, Contact::Auto)
        .expect("open b to a");
    network.pump();
    relay.pump().expect("relay accepts b registration");
    assert_eq!(relay.engine().registration_count(), 2, "case=registrations");

    a.send(Duration::ZERO, 0, b_node, b"hello through relay")
        .expect("send a to b");
    network.pump();
    relay.pump().expect("relay forwards datagram");
    network.pump();

    b.handle(Duration::ZERO, 0, LinkInput::IoReady);
    let mut delivered = None;
    while let Some(output) = b.poll_output() {
        if let LinkOutput::Datagram { peer, bytes } = output {
            delivered = Some((peer, bytes));
        }
    }
    let (peer, bytes) = delivered.expect("datagram delivered");
    assert_eq!(peer, a_node, "case=peer");
    assert_eq!(bytes.as_ref(), b"hello through relay", "case=payload");
}

#[test]
fn reliable_quic_composes_over_hybrid_loopback_link() {
    let relay_addr = endpoint(10_100);
    let a_addr = endpoint(10_101);
    let a_node = node(3);

    let mut network = LoopbackNetwork::new(8);
    let a_io = network.bind(a_addr, 8);
    let engine = HybridEngine::new(a_node, HybridConfig { relay: relay_addr });
    let link = LinkHybrid::new(a_io, engine);
    let reliable = ReliableQuic::new(link);

    assert_eq!(reliable.local_id(), a_node, "case=local_id");

    let mut link = reliable.into_link();
    let _io = link.io();
    let _engine = link.engine();
    link.engine_mut().start();
    link.handle(Duration::ZERO, 0, LinkInput::IoReady);
}

#[test]
fn relayed_frame_from_nonrelay_endpoint_is_ignored() {
    use lattice_link_contract::DatagramIo;

    let relay_addr = endpoint(10_200);
    let attacker_addr = endpoint(10_201);
    let victim_addr = endpoint(10_202);
    let victim_node = node(6);
    let claimed_peer = node(7);

    let mut network = LoopbackNetwork::new(16);
    let attacker_io = network.bind(attacker_addr, 8);
    let victim_io = network.bind(victim_addr, 8);
    let mut victim = LinkHybrid::new(
        victim_io,
        HybridEngine::new(victim_node, HybridConfig { relay: relay_addr }),
    );

    let mut attacker = attacker_io;
    let frame = lattice_relay::RelayFrame::Recv {
        from: claimed_peer,
        payload: bytes::Bytes::from_static(b"spoofed"),
    };
    attacker
        .try_send(&lattice_link_contract::Transmit::new(
            victim_addr,
            frame.encode(),
        ))
        .expect("attacker send");
    network.pump();
    victim.handle(Duration::ZERO, 0, LinkInput::IoReady);

    assert!(
        victim
            .poll_output()
            .is_none_or(|output| !matches!(output, LinkOutput::Datagram { .. })),
        "case=spoofed_datagram_ignored"
    );
}
