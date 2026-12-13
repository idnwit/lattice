//! An engine built without a relay endpoint: PAIR-39 of
//! `docs/specs/core/07-pairing-config.md`, so CX-62 registration never runs.

use super::state::*;
use crate::{HybridInput, HybridOutput};
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, PeerState};
use lattice_link_crypto::Entropy;
use std::net::SocketAddr;
use std::time::Duration;

fn entropy(seed: u8) -> impl FnMut() -> HybridEntropy {
    let mut counter = 0u8;
    move || {
        counter = counter.wrapping_add(1);
        let mut material = [seed; 32];
        material[0] ^= counter;
        HybridEntropy {
            entropy: Entropy::Seeded(material),
            boot: u64::from(seed) + 1,
            session_candidate: u32::from(seed) * 1_000 + u32::from(counter),
        }
    }
}

fn addr(port: u16) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], port))
}

fn relayless(seed: u8) -> HybridEngine {
    HybridEngine::without_relay(NodeKey::from_seed([seed; 32]), entropy(seed))
}

/// Moves every transmit of `from` addressed to `to_addr` into `to`; returns
/// every destination `from` addressed.
fn pump(
    from: &mut HybridEngine,
    from_addr: SocketAddr,
    to: &mut HybridEngine,
    to_addr: SocketAddr,
) -> Vec<SocketAddr> {
    let mut destinations = Vec::new();
    while let Some(output) = from.poll_output() {
        if let HybridOutput::Transmit(transmit) = output {
            destinations.push(transmit.to());
            if transmit.to() == to_addr {
                to.handle(HybridInput::Datagram {
                    from: from_addr,
                    bytes: transmit.bytes().clone(),
                });
            }
        }
    }
    destinations
}

#[test]
fn an_engine_without_relay_never_registers() {
    let mut engine = relayless(1);
    let relay_peer = NodeKey::from_seed([2; 32]).node_id();
    engine.pin(Duration::ZERO, relay_peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, relay_peer, &[Chain::relayed(addr(7_500))])
        .expect("relayed chain");
    for step in 0..40_u64 {
        engine.handle(HybridInput::Timer {
            now: Duration::from_millis(step * 250),
        });
        while let Some(output) = engine.poll_output() {
            if let HybridOutput::Transmit(transmit) = output {
                panic!("case=no_transmit step={step} to={}", transmit.to());
            }
        }
    }
}

#[test]
fn engines_without_relay_connect_over_a_direct_chain() {
    let (a_addr, b_addr) = (addr(7_501), addr(7_502));
    let (mut a, mut b) = (relayless(1), relayless(2));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::direct(b_addr)])
        .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(Duration::ZERO, a_id, &[Chain::direct(a_addr)])
        .expect("chains b");
    for _ in 0..24 {
        for to in pump(&mut a, a_addr, &mut b, b_addr) {
            assert_eq!(to, b_addr, "case=a_sends_only_direct");
        }
        for to in pump(&mut b, b_addr, &mut a, a_addr) {
            assert_eq!(to, a_addr, "case=b_sends_only_direct");
        }
    }
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
}
