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
    RelayClientEngine, RelayClientOutput, RelayFrame, RelayServerConfig, RelayServerEngine,
    VerifyDecision,
};
use lattice_relay_udp::RelayServer;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

mod common;

use common::accept_all_proofs;

fn endpoint(port: u16) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
}

type TestVerifier = fn(&[u8; 32], &[u8; 32], &[u8; 64]) -> VerifyDecision;
type TestServer = RelayServer<LoopbackIo, [u8; 32], TestVerifier, Box<dyn FnMut(&mut [u8; 32])>>;

/// Deterministic test entropy: distinct nonces per fill, no OS access.
fn counter_fill() -> impl FnMut(&mut [u8; 32]) + use<> {
    let mut next = 0u64;
    move |out: &mut [u8; 32]| {
        next = next.wrapping_add(1);
        out.fill(0);
        out[..8].copy_from_slice(&next.to_be_bytes());
    }
}

fn wiring_server(network: &mut LoopbackNetwork, relay_addr: SocketAddr) -> TestServer {
    RelayServer::new(
        network.bind(relay_addr, 8),
        RelayServerEngine::with_verifier(
            RelayServerConfig::default(),
            accept_all_proofs as TestVerifier,
            Box::new(counter_fill()),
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

#[test]
fn engine_mut_applies_owner_disconnect_policy() {
    let relay_addr = endpoint(20_200);
    let client_addr = endpoint(20_201);
    let mut network = LoopbackNetwork::new(8);
    let mut server = wiring_server(&mut network, relay_addr);
    server.engine_mut().handle_at(
        client_addr,
        RelayFrame::ConnectHello { peer: [1; 32] },
        Duration::ZERO,
    );
    // The mock verifier accepts anything; the first counter-fill nonce is 1
    // in big-endian, so this proof answers the pending challenge.
    let mut nonce = [0u8; 32];
    nonce[..8].copy_from_slice(&1u64.to_be_bytes());
    server.engine_mut().handle_at(
        client_addr,
        RelayFrame::ConnectProof {
            peer: [1; 32],
            nonce,
            signature: [0; 64],
        },
        Duration::ZERO,
    );
    assert_eq!(server.engine().registration_count(), 1, "case=registered");
    assert!(
        server.engine_mut().disconnect_endpoint(client_addr),
        "case=disconnect"
    );
    assert_eq!(server.engine().registration_count(), 0, "case=gone");
}

/// Sends every transmit output into the client link.
fn send_outputs(
    client_io: &mut LoopbackIo,
    relay_addr: SocketAddr,
    outputs: Vec<RelayClientOutput<[u8; 32]>>,
) {
    for output in outputs {
        let RelayClientOutput::Transmit(action) = output else {
            continue;
        };
        #[expect(
            clippy::unwrap_used,
            reason = "integration-test helper: loopback sends cannot fail with these queue sizes"
        )]
        client_io
            .try_send(&Transmit::new(relay_addr, action.bytes().clone()))
            .unwrap();
    }
}

#[expect(
    clippy::unwrap_used,
    reason = "integration-test helper: loopback receives cannot fail"
)]
fn recv_event(client_io: &mut LoopbackIo) -> Option<DatagramEvent> {
    client_io.try_recv().unwrap()
}

/// Drains every decodable relay frame waiting in the client mailbox.
fn recv_frames(client_io: &mut LoopbackIo) -> Vec<RelayFrame<[u8; 32]>> {
    let mut frames = Vec::new();
    while let Some(event) = recv_event(client_io) {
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
fn pump_drives_the_full_challenge_response_handshake() {
    let relay_addr = endpoint(20_100);
    let client_addr = endpoint(20_101);
    let mut network = LoopbackNetwork::new(16);
    let mut server = wiring_server(&mut network, relay_addr);
    let mut client_io = network.bind(client_addr, 8);
    // Wiring-mock signer: any signature passes the mock verifier.
    let mut client = RelayClientEngine::new([7; 32], relay_addr, |_nonce: &[u8; 32]| [9u8; 64]);

    // Hello travels through the wiring; the relay answers a challenge.
    send_outputs(&mut client_io, relay_addr, client.connect(Duration::ZERO));
    network.pump();
    server.pump(Duration::ZERO).unwrap();
    network.pump();
    let frames = recv_frames(&mut client_io);
    assert!(
        frames
            .iter()
            .any(|f| matches!(f, RelayFrame::ConnectChallenge { .. })),
        "case=challenge"
    );

    // The client signs the challenge; the proof registers server-side.
    for frame in frames {
        send_outputs(
            &mut client_io,
            relay_addr,
            client.handle_frame(relay_addr, frame, Duration::ZERO),
        );
    }
    network.pump();
    server.pump(Duration::ZERO).unwrap();
    network.pump();
    assert_eq!(server.engine().registration_count(), 1, "case=registered");

    // The accept reaches the client and completes its registration.
    let mut registered = false;
    for frame in recv_frames(&mut client_io) {
        for output in client.handle_frame(relay_addr, frame, Duration::ZERO) {
            registered |= matches!(output, RelayClientOutput::Registered { .. });
        }
    }
    assert!(registered, "case=accept_reached_client");
}
