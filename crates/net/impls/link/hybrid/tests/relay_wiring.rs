//! Cross-crate relay wiring proof: the UDP-style relay server wiring driven
//! over loopback datagram links.
//!
//! These tests compose `lattice-relay-udp` with the loopback adapter — the
//! composition the network design reserves for link-scope integration tests.
//! The verifier is the shared test wiring mock in `common`, not
//! authentication; real ed25519 composition is proven at the engine level in
//! `lattice-link-crypto`'s relay-proof tests.

use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, Transmit};
use lattice_link_loopback::{LoopbackIo, LoopbackNetwork};
use lattice_relay_proto::{
    RelayFrame, RelayRegistration, RelayServerConfig, RelayServerEngine, VerifyDecision, worker_tag,
};
use lattice_relay_udp::RelayServer;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

mod common;

use common::{accept_all_proofs, fixed_mac};

fn endpoint(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

type TestVerifier = fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision;
type TestServer = RelayServer<LoopbackIo, [u8; 32], TestVerifier, fn(&[u8]) -> [u8; 32]>;

fn wiring_server(network: &mut LoopbackNetwork, relay_addr: SocketAddr) -> TestServer {
    RelayServer::new(
        network.bind(relay_addr, 8),
        RelayServerEngine::new(
            RelayServerConfig::default(),
            accept_all_proofs as TestVerifier,
            fixed_mac as fn(&[u8]) -> [u8; 32],
        ),
    )
}

#[test]
fn malformed_datagrams_never_reach_engine_or_send() {
    let relay_addr = endpoint(20_000);
    let client_addr = endpoint(20_001);
    let mut network = LoopbackNetwork::new(8);
    let mut server = wiring_server(&mut network, relay_addr);
    let mut client_io = network.bind(client_addr, 8);
    client_io
        .try_send(&Transmit::new(relay_addr, Bytes::from_static(&[0xff])))
        .unwrap();
    network.pump();
    assert_eq!(server.pump(Duration::ZERO).unwrap(), 0, "case=no_response");
    assert_eq!(server.engine().registration_count(), 0, "case=no_state");
}

#[expect(
    clippy::unwrap_used,
    reason = "integration-test helper: loopback receives cannot fail"
)]
fn recv_event(io: &mut LoopbackIo) -> Option<DatagramEvent> {
    io.try_recv().unwrap()
}

/// Drains every decodable relay frame waiting in a mailbox.
fn recv_frames(io: &mut LoopbackIo) -> Vec<RelayFrame<[u8; 32]>> {
    let mut frames = Vec::new();
    while let Some(event) = recv_event(io) {
        let DatagramEvent::Datagram { bytes, .. } = event else {
            continue;
        };
        if let Ok(frame) = RelayFrame::<[u8; 32]>::decode(&bytes) {
            frames.push(frame);
        }
    }
    frames
}

#[test]
fn pump_registers_a_worker_and_forwards_a_client_datagram() {
    let relay_addr = endpoint(20_100);
    let worker_addr = endpoint(20_101);
    let client_addr = endpoint(20_102);
    let mut network = LoopbackNetwork::new(16);
    let mut server = wiring_server(&mut network, relay_addr);
    let mut worker_io = network.bind(worker_addr, 8);
    let mut client_io = network.bind(client_addr, 8);
    // Wiring-mock signer: any signature passes the mock verifier.
    let mut worker = RelayRegistration::new([7; 32], relay_addr, |_nonce: &[u8; 32]| [9u8; 64]);

    let mut next = worker.tick(Duration::ZERO);
    while let Some(register) = next.take() {
        worker_io
            .try_send(&Transmit::new(relay_addr, register.bytes().clone()))
            .unwrap();
        network.pump();
        server.pump(Duration::ZERO).unwrap();
        network.pump();
        for frame in recv_frames(&mut worker_io) {
            next = worker.handle(relay_addr, &frame, Duration::ZERO).or(next);
        }
    }
    assert!(worker.is_registered(), "case=registered");
    assert_eq!(server.engine().registration_count(), 1);

    let payload = Bytes::from_static(b"opaque");
    let up = RelayFrame::<[u8; 32]>::ByWorker {
        tag: worker_tag(&[7; 32]),
        payload: payload.clone(),
    };
    client_io
        .try_send(&Transmit::new(relay_addr, up.encode()))
        .unwrap();
    network.pump();
    server.pump(Duration::ZERO).unwrap();
    network.pump();
    assert_eq!(
        recv_frames(&mut worker_io),
        vec![RelayFrame::ByClient {
            client: client_addr,
            payload
        }],
        "case=forwarded"
    );
}
