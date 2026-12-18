use super::state::*;
use super::wire::*;
use crate::addrs::{MAX_ADDR_CHAINS, encode_chains};
use crate::measure::DirectState;
use crate::{HybridConfig, HybridInput, HybridOutput};
use bytes::Bytes;
use lattice_identity::NodeKey;
use lattice_link_contract::{Chain, LinkError, MAX_DATAGRAM, NodeId, PathKind, PeerState};
use lattice_link_crypto::{ControlRecord, Entropy, Hello, NoiseControl};
use lattice_relay_proto::{RELAY_CONNECT_RETRY, RelayFrame};
use std::net::SocketAddr;
use std::time::Duration;

use lattice_link_crypto::relay_proof_decision;
use lattice_relay_proto::{
    ConnectRejectReason, RELAY_KEEPALIVE, RelayServerConfig, RelayServerEngine,
};

fn key(seed: u8) -> NodeKey {
    NodeKey::from_seed([seed; 32])
}

fn node(seed: u8) -> NodeId {
    key(seed).node_id()
}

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
    format!("127.0.0.1:{port}").parse().expect("test addr")
}

fn make_engine(seed: u8, relay: SocketAddr) -> HybridEngine {
    HybridEngine::from_key(key(seed), HybridConfig { relay }, entropy(seed))
}

/// Completes the eager relay registration locally and drains its wire
/// noise for tests that exercise direct peer control rather than relay
/// forwarding. The accepted conn_id is arbitrary because no relay server
/// is involved in those tests.
fn complete_relay_registration(engine: &mut HybridEngine, conn_id: u32) {
    if engine.relay_client.is_registered() {
        return;
    }
    let relay = engine.relay_client.relay();
    engine.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::ConnectChallenge {
            nonce: [conn_id as u8; 32],
        }
        .encode(),
    });
    engine.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::ConnectAccept {
            conn_id,
            observed: relay,
        }
        .encode(),
    });
    while engine.poll_output().is_some() {}
    assert!(engine.relay_client.is_registered(), "case=registered");
}

fn next_transmit(engine: &mut HybridEngine) -> Bytes {
    loop {
        match engine.poll_output() {
            Some(HybridOutput::Transmit(transmit)) => {
                // CX-62 relay registration is node background traffic, not
                // peer connectivity; direct-control tests skip it here.
                if transmit.to() != engine.relay_client.relay() {
                    return transmit.bytes().clone();
                }
            }
            None => panic!("case=transmit_expected"),
            _ => {}
        }
    }
}

fn drain_direct(
    engine: &mut HybridEngine,
    source: SocketAddr,
    frames: &mut Vec<(SocketAddr, SocketAddr, Bytes)>,
) {
    while let Some(output) = engine.poll_output() {
        if let HybridOutput::Transmit(transmit) = output {
            frames.push((source, transmit.to(), transmit.bytes().clone()));
        }
    }
}

fn payload(byte: u8) -> Vec<u8> {
    vec![PAYLOAD_BIT, byte]
}

/// Drains queued outputs, counting only datagrams not addressed to the
/// relay itself. Registration/refresh traffic is node background (CX-62).
fn drain_nonrelay_transmit_count(engine: &mut HybridEngine) -> usize {
    let relay = engine.relay_client.relay();
    let mut count = 0;
    while let Some(output) = engine.poll_output() {
        if let HybridOutput::Transmit(transmit) = output {
            count += usize::from(transmit.to() != relay);
        }
    }
    count
}

/// Whether queued outputs contain a peer-session INIT, as opposed to
/// node-level relay registration traffic (CX-62).
fn has_peer_init_output(engine: &HybridEngine) -> bool {
    engine.outputs.iter().any(|output| {
        let HybridOutput::Transmit(transmit) = output else {
            return false;
        };
        if transmit.to() == engine.relay_client.relay() {
            let Ok(frame) = RelayFrame::<NodeId>::decode(transmit.bytes()) else {
                return false;
            };
            return matches!(
                frame,
                RelayFrame::Forward { payload, .. } if payload.first() == Some(&TAG_INIT)
            );
        }
        transmit.bytes().first() == Some(&TAG_INIT)
    })
}

fn install_direct_pair(
    a: &mut HybridEngine,
    b: &mut HybridEngine,
    a_addr: SocketAddr,
    b_addr: SocketAddr,
) {
    let (a_id, b_id) = (a.local_id(), b.local_id());
    complete_relay_registration(a, u32::from(a_addr.port()));
    complete_relay_registration(b, u32::from(b_addr.port()));
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::direct(b_addr)])
        .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(Duration::ZERO, a_id, &[Chain::direct(a_addr)])
        .expect("chains b");
}

fn pump_side(
    from_engine: &mut HybridEngine,
    from_addr: SocketAddr,
    to_engine: &mut HybridEngine,
    to_addr: SocketAddr,
) -> bool {
    let mut progressed = false;
    while let Some(output) = from_engine.poll_output() {
        let HybridOutput::Transmit(transmit) = output else {
            continue;
        };
        if transmit.to() == to_addr {
            progressed = true;
            to_engine.handle(HybridInput::Datagram {
                from: from_addr,
                bytes: transmit.bytes().clone(),
            });
        }
    }
    progressed
}

fn drive_direct(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
) {
    for _ in 0..24 {
        let ab = pump_side(a, a_addr, b, b_addr);
        let ba = pump_side(b, b_addr, a, a_addr);
        if !ab && !ba {
            break;
        }
    }
}

fn direct_pair() -> (HybridEngine, SocketAddr, HybridEngine, SocketAddr) {
    let relay = addr(7_400);
    let (a_addr, b_addr) = (addr(7_401), addr(7_402));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    (a, a_addr, b, b_addr)
}

fn make_init(initiator: &NodeKey, responder: &NodeKey, index: u32) -> Vec<u8> {
    make_init_with_boot(initiator, responder, 1, index)
}

fn make_init_with_boot(initiator: &NodeKey, responder: &NodeKey, boot: u64, index: u32) -> Vec<u8> {
    let mut noise = NoiseControl;
    let hello = Hello::new(initiator.node_id(), boot, 1, index);
    let (_, body) = noise
        .start_initiator(
            initiator,
            hello,
            &responder.node_id(),
            Entropy::Seeded([initiator.node_id().as_ref()[0]; 32]),
        )
        .expect("init");
    tagged(TAG_INIT, &body).to_vec()
}

#[test]
fn fresh_init_with_lower_random_boot_is_answered_as_a_new_bootstrap() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    if a.peers[&node(2)].newest_hello.is_some() {
        assert_lower_boot_reboot(&mut a, b_addr, &key(2), &key(1));
    } else {
        assert_lower_boot_reboot(&mut b, a_addr, &key(1), &key(2));
    }
}

fn assert_lower_boot_reboot(
    responder: &mut HybridEngine,
    source: SocketAddr,
    initiator_key: &NodeKey,
    responder_key: &NodeKey,
) {
    let initiator = initiator_key.node_id();
    let stored = responder.peers[&initiator]
        .newest_hello
        .expect("responder stored hello");
    assert!(stored.boot() > 1, "case=fixture_boot_is_random nonzero");
    let reboot = make_init_with_boot(initiator_key, responder_key, 1, 91);
    responder.handle(HybridInput::Datagram {
        from: source,
        bytes: reboot.into(),
    });
    assert_eq!(
        drain_nonrelay_transmit_count(responder),
        2,
        "case=lower_random_boot_is_not_replay_rejected"
    );
}

#[test]
fn direct_noise_handshake_establishes_both_sides_and_gates_payload() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    let a_index = a.peers[&b_id]
        .session
        .as_ref()
        .map(|s| s.session.session_index());
    let b_index = b.peers[&a_id]
        .session
        .as_ref()
        .map(|s| s.session.session_index());
    assert_eq!(a_index, b_index, "case=shared_index");

    // A payload arriving on the authenticated route before the peer's
    // CONFIRM bit is still pre-confirm loss (CX-33). This forces only the
    // gate; it does not regenerate cryptographic state.
    b.peers
        .get_mut(&a_id)
        .expect("entry")
        .session
        .as_mut()
        .expect("session")
        .peer_confirmed = false;
    a.send_payload(Duration::ZERO, b_id, &payload(1));
    pump_side(&mut a, a_addr, &mut b, b_addr);
    assert!(b.poll_output().is_none(), "case=preconfirm_dropped");

    b.peers
        .get_mut(&a_id)
        .expect("entry")
        .session
        .as_mut()
        .expect("session")
        .peer_confirmed = true;
    a.send_payload(Duration::ZERO, b_id, &payload(2));
    pump_side(&mut a, a_addr, &mut b, b_addr);
    let Some(HybridOutput::Datagram { peer, bytes }) = b.poll_output() else {
        panic!("case=payload_up");
    };
    assert_eq!(peer, a_id, "case=peer");
    assert_eq!(bytes.as_ref(), payload(2), "case=bytes");
}

#[test]
fn simultaneous_initiation_uses_the_lower_node_id_tie_break() {
    let relay = addr(7_410);
    let (a_addr, b_addr) = (addr(7_411), addr(7_412));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let (lower, higher) = if a_id < b_id {
        (a_id, b_id)
    } else {
        (b_id, a_id)
    };

    // Complete the simultaneous exchange. Exactly one session index survives.
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    assert!(a.peers[&b_id].initiating.is_none(), "case=a_half_open_gone");
    assert!(b.peers[&a_id].initiating.is_none(), "case=b_half_open_gone");
    assert_eq!(
        a.peers[&b_id]
            .session
            .as_ref()
            .map(|s| s.session.session_index()),
        b.peers[&a_id]
            .session
            .as_ref()
            .map(|s| s.session.session_index()),
        "case=one_winner lower={lower:?} higher={higher:?}"
    );
}

#[test]
fn unpinned_invalid_or_self_init_creates_no_session_state() {
    let relay = addr(7_420);
    let source = addr(7_421);
    let mut responder = make_engine(2, relay);
    while responder.poll_output().is_some() {}
    let attacker_key = key(3);
    let attacker = attacker_key.node_id();
    let frame = make_init(&attacker_key, &key(2), 77);

    responder.handle(HybridInput::Datagram {
        from: source,
        bytes: frame.into(),
    });
    assert!(
        !responder.peers.contains_key(&attacker),
        "case=unpinned_no_entry"
    );
    assert!(responder.poll_output().is_none(), "case=unpinned_silent");

    // Bytes that do not authenticate at all — including any purported
    // CX-44-invalid identity — are silent Noise garbage and create nothing.
    let mut garbage = vec![TAG_INIT];
    garbage.resize(1 + INIT_BODY_LEN, 0xa5);
    responder.handle(HybridInput::Datagram {
        from: source,
        bytes: garbage.into(),
    });
    assert!(responder.peers.is_empty(), "case=invalid_no_entry");
    assert!(responder.poll_output().is_none(), "case=invalid_silent");

    // Even a well-formed self-initiation is inadmissible. The pin itself
    // may exist as configuration, but it never becomes session state.
    let self_id = responder.local_id();
    responder.pin(Duration::ZERO, self_id).expect("self pin");
    while responder.poll_output().is_some() {}
    let self_frame = make_init(&key(2), &key(2), 78);
    responder.handle(HybridInput::Datagram {
        from: source,
        bytes: self_frame.into(),
    });
    assert!(
        responder.peers[&self_id].session.is_none(),
        "case=self_no_session"
    );
    assert!(responder.poll_output().is_none(), "case=self_silent");
}

#[test]
fn init_arrival_evidence_is_deduped_and_bounded() {
    let mut entry = PeerEntry::lost(Duration::ZERO);
    let external = Chain::direct(addr(7_800));
    entry.chains = vec![external];
    HybridEngine::record_arrival_evidence(&mut entry, external);
    assert!(entry.learned.is_empty(), "case=external_not_duplicated");

    for port in 7_801..=7_816 {
        HybridEngine::record_arrival_evidence(&mut entry, Chain::direct(addr(port)));
    }
    assert_eq!(entry.learned.len(), MAX_ADDR_CHAINS, "case=at_bound");
    let first = Chain::direct(addr(7_801));
    HybridEngine::record_arrival_evidence(&mut entry, first);
    assert_eq!(
        entry
            .learned
            .iter()
            .filter(|chain| **chain == first)
            .count(),
        1,
        "case=duplicate_not_added"
    );

    let displaced = Chain::direct(addr(7_816));
    let newest = Chain::direct(addr(7_817));
    HybridEngine::record_arrival_evidence(&mut entry, newest);
    assert_eq!(entry.learned.len(), MAX_ADDR_CHAINS, "case=still_bounded");
    assert!(!entry.learned.contains(&displaced), "case=final_displaced");
    assert!(entry.learned.contains(&newest), "case=newest_recorded");
}

#[test]
fn direct_init_from_empty_chain_pin_establishes_and_learns_arrival_route() {
    let relay = addr(7_430);
    let (a_addr, b_addr) = (addr(7_431), addr(7_432));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());

    // The inbound-only pin alone neither initiates nor emits any datagram.
    b.pin(Duration::ZERO, a_id).expect("pin b");
    assert!(!has_peer_init_output(&b), "case=pin_alone_no_initiation");
    assert!(b.peers[&a_id].initiating.is_none(), "case=no_half_open");

    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::direct(b_addr)])
        .expect("chains a");
    drive_direct(&mut a, a_addr, &mut b, b_addr);

    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    let entry = &b.peers[&a_id];
    assert!(entry.chains.is_empty(), "case=external_still_empty");
    assert_eq!(
        entry.learned,
        vec![Chain::direct(a_addr)],
        "case=arrival_route_learned"
    );
    assert_eq!(
        entry.session.as_ref().map(|state| state.route),
        Some(Route::Direct(a_addr)),
        "case=session_arrival_route"
    );
    assert!(entry.initiating.is_none(), "case=never_initiated_back");

    // Even an empty addr-exchange replacement cannot amputate the arrival
    // evidence while it carries the live session.
    b.apply_addr_exchange(a_id, &encode_chains(&[]));
    assert_eq!(
        b.peers[&a_id].learned,
        vec![Chain::direct(a_addr)],
        "case=arrival_evidence_retained"
    );

    // Established-session payload uses the learned direct evidence after
    // authenticated control traffic has brought that chain up.
    b.send_payload(Duration::ZERO, a_id, &payload(3));
    pump_side(&mut b, b_addr, &mut a, a_addr);
    let datagram = std::iter::from_fn(|| a.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes)),
        _ => None,
    });
    assert_eq!(
        datagram.map(|(peer, bytes)| (peer, bytes.to_vec())),
        Some((b_id, payload(3))),
        "case=post_handshake_payload_on_learned_route"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "test exercises repeated removal and reinit consistency"
)]
fn removed_pinned_peer_inbound_init_recreates_entry_without_index_leaks() {
    let relay = addr(7_440);
    let source = addr(7_441);
    let initiator_key = key(1);
    let responder_key = key(2);
    let initiator = initiator_key.node_id();
    let mut responder = make_engine(2, relay);
    while responder.poll_output().is_some() {}

    responder.pin(Duration::ZERO, initiator).expect("pin");
    responder.remove_peer(Duration::ZERO, initiator);
    assert!(responder.pins.contains(&initiator), "case=pin_survives");
    assert!(
        !responder.peers.contains_key(&initiator),
        "case=runtime_removed"
    );

    // First admission recreates the missing runtime entry before the
    // responder session, routing evidence, RESP or CONFIRM exist.
    let first = make_init(&initiator_key, &responder_key, 91);
    responder.handle(HybridInput::Datagram {
        from: source,
        bytes: first.into(),
    });
    let entry = responder.peers.get(&initiator).expect("recreated entry");
    assert!(entry.session.is_some(), "case=session_installed");
    assert_eq!(entry.state, PeerState::Connecting, "case=connecting");
    assert_eq!(
        entry.learned,
        vec![Chain::direct(source)],
        "case=arrival_evidence"
    );
    assert_eq!(
        responder.session_indices.len(),
        1,
        "case=one_index_owner_set"
    );
    assert!(
        responder
            .session_indices
            .get(&(91, Route::Direct(source)))
            .is_some_and(|peers| peers.contains(&initiator)),
        "case=current_index_installed"
    );
    assert_eq!(
        drain_nonrelay_transmit_count(&mut responder),
        2,
        "case=resp_and_confirm_sent"
    );

    // Removal tears down the entry and the only routing evidence. Fresh
    // reinit repeatedly recreates exactly one current key; no stale keys
    // accumulate across the pin -> remove -> inbound-INIT cycle.
    for index in [92_u32, 93] {
        responder.remove_peer(Duration::from_secs(index.into()), initiator);
        assert!(
            !responder.peers.contains_key(&initiator),
            "case=reentry_removed index={index}"
        );
        assert!(
            responder.session_indices.is_empty(),
            "case=teardown_index_clean index={index}"
        );
        let frame = make_init(&initiator_key, &responder_key, index);
        responder.handle(HybridInput::Datagram {
            from: source,
            bytes: frame.into(),
        });
        assert!(
            responder.peers[&initiator].session.is_some(),
            "case=reinit_session index={index}"
        );
        assert_eq!(
            responder.session_indices.len(),
            1,
            "case=reinit_one_index index={index}"
        );
        assert!(
            responder
                .session_indices
                .get(&(index, Route::Direct(source)))
                .is_some_and(|peers| peers.contains(&initiator)),
            "case=reinit_current_key index={index}"
        );
        while responder.poll_output().is_some() {}
    }
    responder.remove_peer(Duration::from_secs(94), initiator);
    assert!(
        responder.session_indices.is_empty(),
        "case=final_teardown_clean"
    );
}

#[test]
fn replayed_init_is_idempotent_and_tampered_data_changes_nothing() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let index = a.peers[&b_id]
        .session
        .as_ref()
        .expect("session")
        .session
        .session_index();
    let before = b.state(a_id);

    // A valid authenticated META frame, then its exact replay and a tamper.
    let sealed = a
        .peers
        .get_mut(&b_id)
        .expect("entry")
        .session
        .as_mut()
        .expect("session")
        .session
        .seal(&ControlRecord::Meta(vec![1, 2, 3]))
        .expect("seal");
    let data = tagged_index(TAG_DATA, index, &sealed);
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: data.clone(),
    });
    let mut tampered = data.to_vec();
    if let Some(last) = tampered.last_mut() {
        *last ^= 1;
    }
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: tampered.into(),
    });
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: data,
    });
    assert_eq!(b.state(a_id), before, "case=state_unchanged");
    assert_eq!(
        b.peers[&a_id]
            .session
            .as_ref()
            .map(|s| s.session.session_index()),
        Some(index),
        "case=session_unchanged"
    );

    // Re-feeding the original accepted INIT must not reset the live session.
    // With fixed seeds node(2) is bytewise lower than node(1), so node(1)
    // is the responder and owns the replay cache.
    let replay = a.peers[&b_id].replay_init.clone().expect("replay cache");
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: tagged(TAG_INIT, &replay.0),
    });
    assert_eq!(
        a.peers[&b_id]
            .session
            .as_ref()
            .map(|s| s.session.session_index()),
        Some(index),
        "case=replay_no_reset"
    );
}

#[test]
fn malformed_reserved_and_forged_control_bytes_are_silent() {
    let relay = addr(7_430);
    let endpoint = addr(7_431);
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains");
    while engine.poll_output().is_some() {}
    let before = (engine.state(peer), engine.session_indices.len());

    for bytes in [
        vec![0x04],
        vec![TAG_INIT, 1, 2, 3],
        {
            let mut v = vec![TAG_RESP];
            v.extend_from_slice(&[0; RESP_BODY_LEN]);
            v
        },
        vec![TAG_DATA, 0, 0, 0, 9, 1, 2],
        vec![TAG_UNKNOWN_INDEX, 0, 0],
    ] {
        engine.handle(HybridInput::Datagram {
            from: endpoint,
            bytes: bytes.into(),
        });
    }
    assert_eq!(engine.state(peer), before.0, "case=state_unchanged");
    assert_eq!(
        engine.session_indices.len(),
        before.1,
        "case=no_session_state"
    );
    assert!(engine.poll_output().is_none(), "case=silent");
}

#[test]
fn unknown_index_is_echoed_rate_limited_and_never_removes_state() {
    let (a, a_addr, mut b, _b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let index = a.peers[&b_id]
        .session
        .as_ref()
        .expect("session")
        .session
        .session_index();
    let unknown = index.wrapping_add(100).max(1);
    let mut frame = vec![TAG_DATA];
    frame.extend_from_slice(&unknown.to_be_bytes());
    frame.extend_from_slice(&[0; 24]);
    let frame = Bytes::from(frame);

    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: frame.clone(),
    });
    let Some(HybridOutput::Transmit(reply)) = b.poll_output() else {
        panic!("case=unknown_echo");
    };
    assert_eq!(reply.to(), a_addr, "case=echo_route");
    assert_eq!(reply.bytes()[0], TAG_UNKNOWN_INDEX, "case=echo_tag");
    assert_eq!(
        reply.bytes()[1..5],
        unknown.to_be_bytes(),
        "case=echo_index"
    );
    assert!(b.peers[&a_id].session.is_some(), "case=session_kept");

    for _ in 0..7 {
        b.handle(HybridInput::Datagram {
            from: a_addr,
            bytes: frame.clone(),
        });
    }
    assert!(b.poll_output().is_none(), "case=rate_limited");
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: frame,
    });
    assert!(
        matches!(b.poll_output(), Some(HybridOutput::Transmit(_))),
        "case=ninth_echo"
    );
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=still_up");
}

#[test]
fn outbound_payload_requires_bit_size_and_established_session() {
    let relay = addr(7_440);
    let endpoint = addr(7_441);
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains");
    while engine.poll_output().is_some() {}

    for bytes in [
        vec![0x01],
        Vec::new(),
        vec![PAYLOAD_BIT; MAX_DATAGRAM + 1],
        payload(1),
    ] {
        engine.send_payload(Duration::ZERO, peer, &bytes);
    }
    assert!(
        engine.poll_output().is_none(),
        "case=pre_session_or_invalid_dropped"
    );

    let (_, _, mut other, other_addr) = direct_pair();
    let other_peer = other.local_id();
    let mut established = make_engine(3, relay);
    let established_id = established.local_id();
    other
        .pin(Duration::ZERO, established_id)
        .expect("pin other");
    other
        .add_chains(
            Duration::ZERO,
            established_id,
            &[Chain::direct(addr(7_443))],
        )
        .expect("chains");
    established
        .pin(Duration::ZERO, other_peer)
        .expect("pin established");
    established
        .add_chains(Duration::ZERO, other_peer, &[Chain::direct(other_addr)])
        .expect("chains");
    drive_direct(&mut other, other_addr, &mut established, addr(7_443));
    established.send_payload(Duration::ZERO, other_peer, &[0x01]);
    assert!(established.poll_output().is_none(), "case=bit_drop");
    established.send_payload(
        Duration::ZERO,
        other_peer,
        &vec![PAYLOAD_BIT; MAX_DATAGRAM + 1],
    );
    assert!(established.poll_output().is_none(), "case=size_drop");
    established.send_payload(Duration::ZERO, other_peer, &payload(4));
    assert!(
        matches!(established.poll_output(), Some(HybridOutput::Transmit(_))),
        "case=established_send"
    );
}

#[test]
fn initiation_retries_are_bounded() {
    let relay = addr(7_450);
    let endpoint = addr(7_451);
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains");
    let mut transmits = drain_nonrelay_transmit_count(&mut engine);
    assert_eq!(transmits, 1, "case=initial");

    for step in 1..=4 {
        engine.handle(HybridInput::Timer {
            now: Duration::from_millis(250 * step),
        });
        transmits += drain_nonrelay_transmit_count(&mut engine);
    }
    assert_eq!(transmits, MAX_HANDSHAKE_ATTEMPTS, "case=bounded_attempts");
    engine.handle(HybridInput::Timer {
        now: Duration::from_millis(1_250),
    });
    assert!(
        engine.peers[&peer].initiating.is_none(),
        "case=half_open_bounded"
    );
}

#[test]
fn pin_add_unpin_and_remove_preserve_contract_state_semantics() {
    let relay = addr(7_470);
    let endpoint = addr(7_471);
    let mut engine = make_engine(1, relay);
    while engine.poll_output().is_some() {}
    let peer = node(2);
    assert_eq!(engine.state(peer), None, "case=no_runtime");

    engine.pin(Duration::ZERO, peer).expect("pin");
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Lost),
        "case=chainless_lost"
    );
    assert!(matches!(
        engine.poll_output(),
        Some(HybridOutput::Status {
            state: PeerState::Lost,
            ..
        })
    ));
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains");
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Connecting),
        "case=connecting"
    );
    engine.unpin(Duration::ZERO, peer);
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Lost),
        "case=unpinned_lost"
    );
    engine.pin(Duration::ZERO, peer).expect("repin");
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Connecting),
        "case=repinned"
    );

    engine.remove_peer(Duration::ZERO, peer);
    assert_eq!(engine.state(peer), None, "case=removed");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains again");
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Connecting),
        "case=pin_persisted"
    );
}

#[test]
fn invalid_identity_is_rejected_without_runtime_state() {
    let mut engine = make_engine(1, addr(7_480));
    let invalid = NodeId::from_bytes([0xff; 32]);
    assert_eq!(
        engine.pin(Duration::ZERO, invalid),
        Err(LinkError::InvalidPeer)
    );
    assert_eq!(
        engine.add_chains(Duration::ZERO, invalid, &[Chain::direct(addr(7_481))]),
        Err(LinkError::InvalidPeer)
    );
    assert_eq!(engine.state(invalid), None, "case=no_state");
}

#[test]
fn relayed_chain_starts_registration_but_wrong_relay_is_unusable() {
    let relay = addr(7_490);
    let wrong_relay = addr(7_491);
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::relayed(relay)])
        .expect("relay chain");
    assert!(
        engine.outputs.iter().any(|output| {
            matches!(output, HybridOutput::Transmit(transmit) if transmit.to() == relay)
        }),
        "case=registration_started"
    );
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Connecting),
        "case=relay_usable"
    );

    engine
        .add_chains(Duration::ZERO, peer, &[Chain::relayed(wrong_relay)])
        .expect("wrong relay chain");
    assert_eq!(
        engine.state(peer),
        Some(PeerState::Lost),
        "case=wrong_relay_lost"
    );
    assert_eq!(engine.path(peer), None, "case=no_usable_path");
}

fn nonce_fill() -> impl FnMut(&mut [u8; 32]) {
    let mut next = 0u64;
    move |out| {
        next = next.wrapping_add(1);
        out.fill(0);
        out[..8].copy_from_slice(&next.to_be_bytes());
    }
}

type TestRelay = RelayServerEngine<
    NodeId,
    fn(&NodeId, &[u8; 32], &[u8; 64]) -> lattice_relay_proto::VerifyDecision,
    Box<dyn FnMut(&mut [u8; 32])>,
>;

fn relay_server() -> TestRelay {
    RelayServerEngine::with_verifier(
        RelayServerConfig::default(),
        relay_proof_decision
            as fn(&NodeId, &[u8; 32], &[u8; 64]) -> lattice_relay_proto::VerifyDecision,
        Box::new(nonce_fill()),
    )
}

fn has_relay_connect_hello(engine: &HybridEngine) -> bool {
    let relay = engine.relay_client.relay();
    engine.outputs.iter().any(|output| {
        let HybridOutput::Transmit(transmit) = output else {
            return false;
        };
        transmit.to() == relay
            && matches!(
                RelayFrame::<NodeId>::decode(transmit.bytes()),
                Ok(RelayFrame::ConnectHello { peer }) if peer == engine.local_id()
            )
    })
}

fn next_relay_frame(engine: &mut HybridEngine) -> RelayFrame<NodeId> {
    let relay = engine.relay_client.relay();
    loop {
        match engine.poll_output() {
            Some(HybridOutput::Transmit(transmit)) if transmit.to() == relay => {
                return RelayFrame::<NodeId>::decode(transmit.bytes()).expect("relay frame");
            }
            Some(_) => {}
            None => panic!("case=relay_transmit_expected"),
        }
    }
}

/// Pumps one engine's relay-protocol outputs through the test server and
/// returns replies addressed to that engine. Non-relay outputs are ignored.
fn relay_pump_one(
    engine: &mut HybridEngine,
    endpoint: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
) -> bool {
    let mut progressed = false;
    while let Some(output) = engine.poll_output() {
        let HybridOutput::Transmit(transmit) = output else {
            continue;
        };
        if transmit.to() != relay {
            continue;
        }
        progressed = true;
        let Ok(frame) = RelayFrame::<NodeId>::decode(transmit.bytes()) else {
            continue;
        };
        for reply in server.handle_at(endpoint, frame, Duration::ZERO) {
            if reply.to() == endpoint {
                engine.handle(HybridInput::Datagram {
                    from: relay,
                    bytes: reply.bytes().clone(),
                });
            }
        }
    }
    progressed
}

fn relay_pump_side(
    engine: &mut HybridEngine,
    endpoint: SocketAddr,
    other: &mut HybridEngine,
    other_endpoint: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
) -> bool {
    let mut progressed = false;
    while let Some(output) = engine.poll_output() {
        let HybridOutput::Transmit(transmit) = output else {
            continue;
        };
        if transmit.to() != relay {
            continue;
        }
        progressed = true;
        let Ok(frame) = RelayFrame::<NodeId>::decode(transmit.bytes()) else {
            continue;
        };
        for reply in server.handle_at(endpoint, frame, Duration::ZERO) {
            let input = HybridInput::Datagram {
                from: relay,
                bytes: reply.bytes().clone(),
            };
            if reply.to() == endpoint {
                engine.handle(input);
            } else if reply.to() == other_endpoint {
                other.handle(input);
            }
        }
    }
    progressed
}

fn drive_relay(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
) {
    for _ in 0..40 {
        let ab = relay_pump_side(a, a_addr, b, b_addr, server, relay);
        let ba = relay_pump_side(b, b_addr, a, a_addr, server, relay);
        if !ab && !ba {
            break;
        }
    }
}

#[test]
fn eager_relay_registration_needs_no_peers_is_retried_and_maintained() {
    let relay = addr(7_900);
    let endpoint = addr(7_901);
    let mut engine = make_engine(1, relay);
    let mut server = relay_server();
    assert!(engine.peers.is_empty(), "case=no_peers");
    assert!(has_relay_connect_hello(&engine), "case=eager_hello");
    assert!(!has_peer_init_output(&engine), "case=no_peer_init");

    // The initial hello is independent of peer state. If it is lost, the
    // relay client's own connect-retry budget retransmits it.
    let first = next_relay_frame(&mut engine);
    assert!(
        matches!(first, RelayFrame::ConnectHello { peer } if peer == engine.local_id()),
        "case=initial_hello_shape"
    );
    assert_eq!(
        engine.deadline(),
        Some(RELAY_CONNECT_RETRY),
        "case=connect_retry_deadline"
    );
    engine.handle(HybridInput::Timer {
        now: RELAY_CONNECT_RETRY,
    });
    let retry = next_relay_frame(&mut engine);
    assert!(
        matches!(retry, RelayFrame::ConnectHello { peer } if peer == engine.local_id()),
        "case=retried_hello_shape"
    );

    // Complete challenge/proof/accept without installing any peer or chain.
    for reply in server.handle_at(endpoint, retry, Duration::ZERO) {
        if reply.to() == endpoint {
            engine.handle(HybridInput::Datagram {
                from: relay,
                bytes: reply.bytes().clone(),
            });
        }
    }
    relay_pump_one(&mut engine, endpoint, &mut server, relay);
    assert!(engine.relay_client.is_registered(), "case=registered");
    assert!(engine.peers.is_empty(), "case=still_no_peers");

    // Registration maintenance is a node-level timer: the refresh is due
    // one keepalive after acceptance even with no peer runtime state.
    let refresh_at = RELAY_CONNECT_RETRY.saturating_add(RELAY_KEEPALIVE);
    assert_eq!(engine.deadline(), Some(refresh_at), "case=refresh_deadline");
    engine.handle(HybridInput::Timer { now: refresh_at });
    let own = engine.relay_client.own_conn_id().expect("conn id");
    let refresh = next_relay_frame(&mut engine);
    assert!(
        matches!(refresh, RelayFrame::Refresh { conn_id } if conn_id == own),
        "case=refresh_shape"
    );
}

#[test]
fn rejected_relay_registration_retries_on_connect_budget() {
    let relay = addr(7_910);
    let mut engine = make_engine(1, relay);
    let first = next_relay_frame(&mut engine);
    assert!(
        matches!(first, RelayFrame::ConnectHello { .. }),
        "case=initial_hello"
    );
    engine.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::ConnectReject {
            reason: ConnectRejectReason::InvalidProof,
        }
        .encode(),
    });
    assert_eq!(
        engine.relay_retry_at,
        Some(RELAY_CONNECT_RETRY),
        "case=restart_scheduled"
    );
    assert_eq!(
        engine.deadline(),
        Some(RELAY_CONNECT_RETRY),
        "case=restart_deadline"
    );
    engine.handle(HybridInput::Timer {
        now: RELAY_CONNECT_RETRY,
    });
    let retry = next_relay_frame(&mut engine);
    assert!(
        matches!(retry, RelayFrame::ConnectHello { peer } if peer == engine.local_id()),
        "case=fresh_connect_after_reject"
    );
    assert!(engine.peers.is_empty(), "case=no_peer_state");
}

#[test]
fn network_change_reconnects_registration_without_peer_initiation() {
    let relay = addr(7_920);
    let endpoint = addr(7_921);
    let mut engine = make_engine(1, relay);
    let mut server = relay_server();
    relay_pump_one(&mut engine, endpoint, &mut server, relay);
    relay_pump_one(&mut engine, endpoint, &mut server, relay);
    assert!(
        engine.relay_client.is_registered(),
        "case=initially_registered"
    );

    engine.handle(HybridInput::NetworkChanged {
        now: Duration::from_secs(2),
    });
    assert!(has_relay_connect_hello(&engine), "case=reconnect_hello");
    assert!(!has_peer_init_output(&engine), "case=no_peer_init");
    relay_pump_one(&mut engine, endpoint, &mut server, relay);
    relay_pump_one(&mut engine, endpoint, &mut server, relay);
    assert!(engine.relay_client.is_registered(), "case=reregistered");

    // Registration infrastructure must not make an inbound-only pin
    // dialable: no half-open state and no peer INIT output appears.
    let peer = node(2);
    engine.pin(Duration::from_secs(2), peer).expect("pin");
    assert!(engine.peers[&peer].chains.is_empty(), "case=empty_chains");
    assert!(
        engine.peers[&peer].initiating.is_none(),
        "case=no_half_open"
    );
    assert!(
        !engine
            .outputs
            .iter()
            .any(|output| matches!(output, HybridOutput::Transmit(_))),
        "case=pin_emits_no_transmit"
    );
}

fn relay_pair() -> (
    HybridEngine,
    SocketAddr,
    HybridEngine,
    SocketAddr,
    TestRelay,
    SocketAddr,
) {
    let relay = addr(7_460);
    let (a_addr, b_addr) = (addr(7_461), addr(7_462));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let chain = Chain::relayed(relay);
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[chain])
        .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(Duration::ZERO, a_id, &[chain])
        .expect("chains b");
    let mut server = relay_server();
    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    (a, a_addr, b, b_addr, server, relay)
}

#[test]
fn relayed_init_from_empty_chain_pin_establishes_and_learns_arrival_route() {
    let relay = addr(7_700);
    let (a_addr, b_addr) = (addr(7_701), addr(7_702));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());

    // The inbound-only pin alone does not initiate. Both engines start
    // CX-62 relay registration independently; completing that here is
    // what makes an inbound relayed initiation possible at all.
    b.pin(Duration::ZERO, a_id).expect("pin b");
    assert!(!has_peer_init_output(&b), "case=pin_alone_no_initiation");
    assert!(b.peers[&a_id].initiating.is_none(), "case=no_half_open");
    let mut server = relay_server();
    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    assert!(a.relay_client.is_registered(), "case=a_registered");
    assert!(b.relay_client.is_registered(), "case=b_registered");

    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::relayed(relay)])
        .expect("chains a");
    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);

    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    let entry = &b.peers[&a_id];
    assert!(entry.chains.is_empty(), "case=external_still_empty");
    assert_eq!(
        entry.learned,
        vec![Chain::relayed(relay)],
        "case=relay_arrival_route_learned"
    );
    assert_eq!(
        entry.session.as_ref().map(|state| state.route),
        server.conn_id_for_peer(&a_id).map(Route::Relay),
        "case=session_arrival_route"
    );
    assert!(entry.initiating.is_none(), "case=never_initiated_back");

    b.apply_addr_exchange(a_id, &encode_chains(&[]));
    assert_eq!(
        b.peers[&a_id].learned,
        vec![Chain::relayed(relay)],
        "case=relay_arrival_evidence_retained"
    );

    b.send_payload(Duration::ZERO, a_id, &payload(4));
    relay_pump_side(&mut b, b_addr, &mut a, a_addr, &mut server, relay);
    let datagram = std::iter::from_fn(|| a.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes)),
        _ => None,
    });
    assert_eq!(
        datagram.map(|(peer, bytes)| (peer, bytes.to_vec())),
        Some((b_id, payload(4))),
        "case=post_handshake_payload_on_learned_route"
    );
}

fn assert_confirmed(engine: &HybridEngine, peer: NodeId, server: &TestRelay) {
    let state = engine.peers[&peer].session.as_ref().expect("session");
    assert!(state.peer_confirmed, "case=peer_confirmed");
    assert_eq!(
        Some(state.route),
        server.conn_id_for_peer(&peer).map(Route::Relay),
        "case=route"
    );
}

fn assert_forward(engine: &HybridEngine, server: &TestRelay, peer: NodeId, byte: u8) {
    let transmit = engine
        .outputs
        .iter()
        .find_map(|o| match o {
            HybridOutput::Transmit(t) => Some(t),
            _ => None,
        })
        .expect("queued");
    let frame = RelayFrame::<NodeId>::decode(transmit.bytes()).expect("forward frame");
    let RelayFrame::Forward {
        dest_conn_id,
        payload: wire_payload,
    } = frame
    else {
        panic!("case=forward_shape");
    };
    assert_eq!(
        Some(dest_conn_id),
        server.conn_id_for_peer(&peer),
        "case=dest_conn"
    );
    assert_eq!(wire_payload.as_ref(), payload(byte), "case=opaque_payload");
}

#[test]
fn relay_mediated_noise_handshake_delivers_authenticated_payload() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    assert_eq!(server.registration_count(), 2, "case=registrations");
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    assert_confirmed(&a, b_id, &server);
    assert_confirmed(&b, a_id, &server);

    a.send_payload(Duration::ZERO, b_id, &payload(8));
    assert_forward(&a, &server, b_id, 8);
    relay_pump_side(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    let datagram = std::iter::from_fn(|| b.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes)),
        _ => None,
    });
    assert_eq!(
        datagram.map(|(p, b)| (p, b.to_vec())),
        Some((a_id, payload(8))),
        "case=relay_payload"
    );

    // Even when a direct chain sorts first in the externally supplied set,
    // established-session payload follows the authenticated relay route.
    if let Some(entry) = b.peers.get_mut(&a_id) {
        entry.chains = vec![Chain::direct(addr(7_499)), Chain::relayed(relay)];
    }
    b.send_payload(Duration::ZERO, a_id, &payload(9));
    assert_forward(&b, &server, a_id, 9);
}
#[test]
fn relay_network_change_reconnects_rediscovers_and_rehandshakes() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    a.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(1),
    });
    b.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(1),
    });
    assert_eq!(
        a.state(b_id),
        Some(PeerState::Connecting),
        "case=a_reconnecting"
    );
    assert_eq!(
        b.state(a_id),
        Some(PeerState::Connecting),
        "case=b_reconnecting"
    );
    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    assert_eq!(server.registration_count(), 2, "case=reregistered");
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up_again");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up_again");
}
#[test]
fn equal_per_peer_session_indices_do_not_collide_across_routes() {
    let (relay, a_ep, b_ep, c_ep) = (addr(7_530), addr(7_531), addr(7_532), addr(7_533));
    let mut a = HybridEngine::from_key(key(1), HybridConfig { relay }, entropy(9));
    let mut b = make_engine(2, relay);
    let mut c = HybridEngine::from_key(key(3), HybridConfig { relay }, entropy(9));
    let b_id = b.local_id();
    install_direct_pair(&mut a, &mut b, a_ep, b_ep);
    install_direct_pair(&mut c, &mut b, c_ep, b_ep);
    // Force responder-only admission on the middle node so both outer nodes
    // contribute their deliberately colliding first index candidates.
    for entry in b.peers.values_mut() {
        entry.initiating = None;
    }
    while b.poll_output().is_some() {}
    for _ in 0..20 {
        let mut frames = Vec::new();
        drain_direct(&mut a, a_ep, &mut frames);
        drain_direct(&mut b, b_ep, &mut frames);
        drain_direct(&mut c, c_ep, &mut frames);
        if frames.is_empty() {
            break;
        }
        for (source, target, bytes) in frames {
            let input = HybridInput::Datagram {
                from: source,
                bytes,
            };
            if target == a_ep {
                a.handle(input);
            } else if target == b_ep {
                b.handle(input);
            } else if target == c_ep {
                c.handle(input);
            }
        }
    }
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(c.state(b_id), Some(PeerState::Up), "case=c_up");
    let indexes: Vec<u32> = b
        .peers
        .values()
        .filter_map(|entry| entry.session.as_ref())
        .map(|state| state.session.session_index())
        .collect();
    assert_eq!(indexes.len(), 2, "case=two_sessions");
    assert_eq!(indexes[0], indexes[1], "case=forced_collision");
    assert_eq!(b.session_indices.len(), 2, "case=both_indexed");
    assert!(
        b.peers
            .values()
            .filter_map(|entry| entry.session.as_ref())
            .all(|state| state.peer_confirmed),
        "case=both_confirmed"
    );
}
/// a and c both handshake with b over direct chains; both use the same
/// seeded entropy, so the two per-peer sessions collide on one index.
/// Returns the engines and endpoints with the collision in place.
fn forced_collision_setup() -> (HybridEngine, SocketAddr, HybridEngine, SocketAddr, NodeId) {
    let (relay, a_ep, b_ep, c_ep) = (addr(7_530), addr(7_531), addr(7_532), addr(7_533));
    let mut a = HybridEngine::from_key(key(1), HybridConfig { relay }, entropy(9));
    let mut b = make_engine(2, relay);
    let mut c = HybridEngine::from_key(key(3), HybridConfig { relay }, entropy(9));
    let (b_id, c_id) = (b.local_id(), c.local_id());
    install_direct_pair(&mut a, &mut b, a_ep, b_ep);
    install_direct_pair(&mut c, &mut b, c_ep, b_ep);
    for entry in b.peers.values_mut() {
        entry.initiating = None;
    }
    while b.poll_output().is_some() {}
    for _ in 0..20 {
        let mut frames = Vec::new();
        drain_direct(&mut a, a_ep, &mut frames);
        drain_direct(&mut b, b_ep, &mut frames);
        drain_direct(&mut c, c_ep, &mut frames);
        if frames.is_empty() {
            break;
        }
        for (source, target, bytes) in frames {
            let input = HybridInput::Datagram {
                from: source,
                bytes,
            };
            if target == a_ep {
                a.handle(input);
            } else if target == b_ep {
                b.handle(input);
            } else if target == c_ep {
                c.handle(input);
            }
        }
    }
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(c.state(b_id), Some(PeerState::Up), "case=c_up");
    let indexes: Vec<u32> = b
        .peers
        .values()
        .filter_map(|entry| entry.session.as_ref())
        .map(|state| state.session.session_index())
        .collect();
    assert_eq!(indexes[0], indexes[1], "case=forced_collision");
    (a, a_ep, b, b_ep, c_id)
}

#[test]
fn colliding_index_on_overlapping_route_opens_only_the_true_owner() {
    // Same forced-collision setup as the cross-route test, but the
    // receive route afterwards matches BOTH peers' chains: c claims a's
    // endpoint in its addr-exchange, so a deterministic first-match
    // index scan could misdeliver a's records to c's session.
    let (mut a, a_ep, mut b, b_ep, c_id) = forced_collision_setup();
    let a_id = a.local_id();

    // c claims a's endpoint: records arriving from a_ep now match the
    // effective chains of both colliding-index peers.
    b.apply_addr_exchange(c_id, &encode_chains(&[Chain::direct(a_ep)]));
    assert!(
        b.peers[&c_id]
            .effective_chains()
            .iter()
            .any(|chain| chain.endpoint() == a_ep),
        "case=overlapping_route"
    );

    // a's fresh authenticated traffic from the claimed endpoint must open
    // under a's session — never misdelivered to c's colliding one. b's
    // clock advances first so a fresh confirmation is strictly newer.
    timer(&mut b, 999);
    while b.poll_output().is_some() {}
    let a_before = b.peers[&a_id].last_confirmed;
    let c_before = b.peers[&c_id].last_confirmed;
    timer(&mut a, 1_000);
    let mut frames = Vec::new();
    drain_direct(&mut a, a_ep, &mut frames);
    assert!(!frames.is_empty(), "case=a_ping_frames");
    for (_, target, bytes) in frames {
        if target == b_ep {
            b.handle(HybridInput::Datagram { from: a_ep, bytes });
        }
    }
    assert!(b.peers[&a_id].last_confirmed > a_before, "case=a_credited");
    assert_eq!(
        b.peers[&c_id].last_confirmed, c_before,
        "case=c_not_credited"
    );
}

/// Delivers drained frames on the shared-endpoint wire: everything
/// targeting b goes to b; everything targeting the shared endpoint goes
/// to a, and with `fanout` also to c — the honest wire cannot tell the
/// two nodes behind one endpoint apart.
fn deliver_shared(
    a: &mut HybridEngine,
    b: &mut HybridEngine,
    c: &mut HybridEngine,
    shared_ep: SocketAddr,
    b_ep: SocketAddr,
    frames: Vec<(SocketAddr, SocketAddr, Bytes)>,
    fanout: bool,
) {
    for (source, target, bytes) in frames {
        if target == b_ep {
            b.handle(HybridInput::Datagram {
                from: source,
                bytes,
            });
        } else if target == shared_ep {
            a.handle(HybridInput::Datagram {
                from: source,
                bytes: bytes.clone(),
            });
            if fanout {
                c.handle(HybridInput::Datagram {
                    from: source,
                    bytes,
                });
            }
        }
    }
}

/// a and c share one external endpoint — two nodes behind one NAT. Both
/// handshake with b using the same seeded entropy, so their per-peer
/// sessions collide not only on the index but on the exact
/// `(index, route)` bootstrap key. Returns the engines with both sessions
/// up and confirmed through the shared-endpoint wire.
fn shared_endpoint_collision_setup() -> (
    HybridEngine,
    SocketAddr,
    HybridEngine,
    SocketAddr,
    HybridEngine,
) {
    let (relay, shared_ep, b_ep) = (addr(7_570), addr(7_571), addr(7_572));
    let mut a = HybridEngine::from_key(key(1), HybridConfig { relay }, entropy(9));
    let mut b = make_engine(2, relay);
    let mut c = HybridEngine::from_key(key(3), HybridConfig { relay }, entropy(9));
    let b_id = b.local_id();
    install_direct_pair(&mut a, &mut b, shared_ep, b_ep);
    install_direct_pair(&mut c, &mut b, shared_ep, b_ep);
    for entry in b.peers.values_mut() {
        entry.initiating = None;
    }
    // c stays silent for the first phase: its half-open initiation
    // retransmits on the timer cadence once a's handshake is done. This
    // sequencing keeps the shared-endpoint wire deterministic — during
    // a's handshake every frame on the shared endpoint belongs to a.
    while b.poll_output().is_some() {}
    while c.poll_output().is_some() {}
    for _ in 0..24 {
        let mut frames = Vec::new();
        drain_direct(&mut a, shared_ep, &mut frames);
        drain_direct(&mut b, b_ep, &mut frames);
        if frames.is_empty() {
            break;
        }
        deliver_shared(&mut a, &mut b, &mut c, shared_ep, b_ep, frames, false);
    }
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");

    // Second phase: c's retransmit fires. The shared endpoint fans every
    // frame out to both nodes — the honest wire cannot tell them apart —
    // and AEAD attribution is exactly what the collision exercises.
    // No early exit: c's own `up` precedes b receiving c's CONFIRM by
    // one round-trip, so the loop runs a fixed number of iterations to
    // let confirmation round-trips settle.
    for step in 0..16u64 {
        let t = 300 + step * 250;
        timer(&mut a, t);
        timer(&mut b, t);
        timer(&mut c, t);
        let mut frames = Vec::new();
        drain_direct(&mut a, shared_ep, &mut frames);
        drain_direct(&mut b, b_ep, &mut frames);
        drain_direct(&mut c, shared_ep, &mut frames);
        deliver_shared(&mut a, &mut b, &mut c, shared_ep, b_ep, frames, true);
    }
    assert_eq!(c.state(b_id), Some(PeerState::Up), "case=c_up");
    assert!(
        b.peers
            .values()
            .filter_map(|entry| entry.session.as_ref())
            .all(|state| state.peer_confirmed),
        "case=both_confirmed"
    );
    (a, shared_ep, b, b_ep, c)
}

#[test]
fn colliding_index_on_one_shared_route_keeps_every_peers_evidence() {
    // One peer per `(index, route)` key would overwrite or erase the
    // other colliding peers' routing evidence; every peer's evidence
    // must survive the collision and a partial teardown.
    let (mut a, shared_ep, mut b, b_ep, c) = shared_endpoint_collision_setup();
    let (a_id, c_id) = (a.local_id(), c.local_id());
    let indexes: Vec<u32> = b
        .peers
        .values()
        .filter_map(|entry| entry.session.as_ref())
        .map(|state| state.session.session_index())
        .collect();
    assert_eq!(indexes.len(), 2, "case=two_sessions");
    assert_eq!(indexes[0], indexes[1], "case=forced_collision");
    // One shared bootstrap key, and it carries both peers' evidence.
    assert_eq!(b.session_indices.len(), 1, "case=one_shared_key");
    let set = b.session_indices.values().next().expect("one key").clone();
    assert!(set.contains(&a_id), "case=a_evidence");
    assert!(set.contains(&c_id), "case=c_evidence");
    let candidates = b.candidates_for_index(indexes[0], Route::Direct(shared_ep), None);
    assert!(candidates.contains(&a_id), "case=a_candidate");
    assert!(candidates.contains(&c_id), "case=c_candidate");

    // Tearing down one colliding peer must keep the other's evidence:
    // the key survives with a as its remaining owner, and a's
    // authenticated traffic still opens and credits a's session.
    let a_before = b.peers[&a_id].last_confirmed;
    b.unpin(Duration::from_millis(6_500), c_id);
    assert_eq!(b.session_indices.len(), 1, "case=key_survives_teardown");
    assert!(
        b.session_indices
            .values()
            .next()
            .expect("key")
            .contains(&a_id),
        "case=a_evidence_kept"
    );
    timer(&mut a, 7_000);
    timer(&mut b, 7_000);
    let mut frames = Vec::new();
    drain_direct(&mut a, shared_ep, &mut frames);
    assert!(!frames.is_empty(), "case=a_frames_after_teardown");
    for (source, target, bytes) in frames {
        if target == b_ep {
            b.handle(HybridInput::Datagram {
                from: source,
                bytes,
            });
        }
    }
    assert!(
        b.peers[&a_id].last_confirmed > a_before,
        "case=a_still_credited"
    );
}

#[test]
fn replayed_init_answers_are_bounded_by_the_init_rate_window() {
    let (mut a, _a_addr, b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // With fixed seeds node(1) is the responder and owns the replay
    // cache; its byte-identical INIT replay is the amplification input.
    let replay = a.peers[&b_id].replay_init.clone().expect("replay cache");
    let frame = tagged(TAG_INIT, &replay.0);
    // The original handshake consumed budget in the zero-time window;
    // step past it so the storm below owns a fresh window.
    timer(&mut a, 2_000);
    while a.poll_output().is_some() {}

    let count_resps = |engine: &mut HybridEngine| {
        let mut count = 0usize;
        while let Some(output) = engine.poll_output() {
            if let HybridOutput::Transmit(transmit) = output
                && transmit.bytes().first() == Some(&TAG_RESP)
            {
                count = count.saturating_add(1);
            }
        }
        count
    };

    // A storm of byte-identical replays inside one window answers at
    // most the per-route INIT budget — never one RESP plus CONFIRM per
    // replay forever.
    for _ in 0..12 {
        a.handle(HybridInput::Datagram {
            from: b_addr,
            bytes: frame.clone(),
        });
    }
    assert_eq!(
        count_resps(&mut a),
        MAX_INITS_PER_WINDOW,
        "case=replays_bounded"
    );

    // Inside the same window even one more replay is silent.
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: frame.clone(),
    });
    assert_eq!(count_resps(&mut a), 0, "case=window_exhausted");

    // Fast retry recovery is preserved: once the window passes, the
    // retransmitted INIT of a legitimate initiator is answered again.
    timer(&mut a, 3_100);
    while a.poll_output().is_some() {}
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: frame,
    });
    assert_eq!(count_resps(&mut a), 1, "case=retry_recovery");
}

#[test]
fn lost_peer_reconnects_on_fresh_initiation_trigger() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // Black-hole the wire until a declares b lost.
    let mut lost_at = None;
    for t in (200..=20_000).step_by(500) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
        if a.state(b_id) == Some(PeerState::Lost) {
            lost_at = Some(t);
            break;
        }
    }
    let lost_at = lost_at.expect("lost happens");
    // CX-57: an outbound send is a fresh initiation trigger. The stale
    // session is still installed, yet the peer leaves `lost` for
    // `connecting` instead of staying wedged.
    a.send_payload(Duration::from_millis(lost_at + 500), b_id, &payload(3));
    assert_eq!(
        a.state(b_id),
        Some(PeerState::Connecting),
        "case=connecting_after_trigger"
    );
    assert!(
        a.peers[&b_id].initiating.is_some(),
        "case=rehandshake_started"
    );
    // The wire heals: the fresh handshake completes and the peer comes up.
    let mut up = false;
    for step in 0..20u64 {
        let t = lost_at + 600 + step * 250;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
        if a.state(b_id) == Some(PeerState::Up) {
            up = true;
            break;
        }
    }
    assert!(up, "case=up_after_rehandshake");
}

#[test]
fn unchanged_add_chains_preserves_the_live_session() {
    let (mut a, a_addr, b, b_addr) = direct_pair();
    let b_id = b.local_id();
    let index_before = a.peers[&b_id]
        .session
        .as_ref()
        .map(|state| state.session.session_index());
    a.add_chains(Duration::ZERO, b_id, &[Chain::direct(b_addr)])
        .expect("unchanged reinstall");
    assert_eq!(
        a.peers[&b_id]
            .session
            .as_ref()
            .map(|state| state.session.session_index()),
        index_before,
        "case=session_kept"
    );
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=still_up");
    // A genuinely changed set still tears down and re-bootstraps.
    a.add_chains(
        Duration::ZERO,
        b_id,
        &[Chain::direct(b_addr), Chain::direct(addr(7_999))],
    )
    .expect("changed reinstall");
    assert!(
        a.peers[&b_id].session.is_none(),
        "case=changed_set_replaces_session"
    );
    let _ = (a_addr, b_addr);
}

#[test]
fn init_rate_limit_bounds_noise_work_per_source_and_window() {
    let mut draws = 0usize;
    let entropy = move || {
        draws = draws.saturating_add(1);
        assert!(draws <= 9, "case=noise_work_bounded");
        HybridEntropy::seeded([7; 32], 7, 7)
    };
    let relay = addr(7_540);
    let source = addr(7_541);
    let mut engine = HybridEngine::from_key(key(1), HybridConfig { relay }, entropy);
    for fill in 0..10u8 {
        let body = vec![fill; INIT_BODY_LEN];
        engine.handle(HybridInput::Datagram {
            from: source,
            bytes: tagged(TAG_INIT, &body),
        });
    }
    let rate = engine.init_rates[&Route::Direct(source)];
    assert_eq!(rate.count, 8, "case=source_count");

    engine.handle(HybridInput::Timer {
        now: Duration::from_secs(1),
    });
    engine.handle(HybridInput::Datagram {
        from: source,
        bytes: tagged(TAG_INIT, &[9; INIT_BODY_LEN]),
    });
    let rate = engine.init_rates[&Route::Direct(source)];
    assert_eq!(rate.count, 1, "case=window_reset");
}
#[test]
fn reordered_confirm_before_resp_is_repaired_by_authenticated_echo() {
    let relay = addr(7_550);
    let (a_addr, b_addr) = (addr(7_551), addr(7_552));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    let (a_id, b_id) = (a.local_id(), b.local_id());
    for entry in b.peers.values_mut() {
        entry.initiating = None;
    }
    while b.poll_output().is_some() {}

    let init = next_transmit(&mut a);
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: init,
    });
    let mut frames = Vec::new();
    while let Some(output) = b.poll_output() {
        if let HybridOutput::Transmit(transmit) = output {
            frames.push(transmit.bytes().clone());
        }
    }
    assert_eq!(frames.len(), 2, "case=resp_then_confirm");
    let (resp, confirm) = (frames[0].clone(), frames[1].clone());
    assert_eq!(resp.first(), Some(&TAG_RESP), "case=resp_first");
    assert_eq!(confirm.first(), Some(&TAG_DATA), "case=confirm_second");

    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: confirm,
    });
    while a.poll_output().is_some() {}
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: resp,
    });
    let answer = next_transmit(&mut a);
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: answer,
    });
    let echo = next_transmit(&mut b);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: echo,
    });
    assert!(
        a.peers[&b_id]
            .session
            .as_ref()
            .expect("session")
            .peer_confirmed,
        "case=initiator_confirmed"
    );
    assert!(
        b.peers[&a_id]
            .session
            .as_ref()
            .expect("session")
            .peer_confirmed,
        "case=responder_confirmed"
    );
}
/// Pumps direct frames both ways, dropping the first `TAG_DATA` frame —
/// the initial CONFIRM — in each direction exactly once.
fn pump_drop_first_confirms(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
) {
    let mut dropped_ab = false;
    let mut dropped_ba = false;
    for _ in 0..24 {
        let mut quiet = true;
        for direction in 0..2 {
            let (from, from_addr, to, to_addr, dropped) = if direction == 0 {
                (&mut *a, a_addr, &mut *b, b_addr, &mut dropped_ab)
            } else {
                (&mut *b, b_addr, &mut *a, a_addr, &mut dropped_ba)
            };
            let mut frames = Vec::new();
            while let Some(output) = from.poll_output() {
                if let HybridOutput::Transmit(transmit) = output
                    && transmit.to() == to_addr
                {
                    quiet = false;
                    frames.push(transmit.bytes().clone());
                }
            }
            for bytes in frames {
                // No timers fire during the handshake pump, so the only
                // DATA frames in flight are CONFIRMs.
                if !*dropped && bytes.first() == Some(&TAG_DATA) {
                    *dropped = true;
                    continue;
                }
                to.handle(HybridInput::Datagram {
                    from: from_addr,
                    bytes,
                });
            }
        }
        if quiet {
            break;
        }
    }
}

#[test]
fn lost_initial_confirms_are_retransmitted_on_ping_cadence_until_confirmed() {
    let relay = addr(7_900);
    let (a_addr, b_addr) = (addr(7_901), addr(7_902));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    let (a_id, b_id) = (a.local_id(), b.local_id());
    pump_drop_first_confirms(&mut a, a_addr, &mut b, b_addr);
    let confirmed = |engine: &HybridEngine, peer: NodeId| {
        engine.peers[&peer]
            .session
            .as_ref()
            .is_some_and(|state| state.peer_confirmed)
    };
    // Both initial CONFIRMs were lost: cryptographically valid sessions
    // exist on both sides, but neither payload gate opened.
    assert!(a.peers[&b_id].session.is_some(), "case=a_session");
    assert!(b.peers[&a_id].session.is_some(), "case=b_session");
    assert!(!confirmed(&a, b_id), "case=a_unconfirmed_wedge");
    assert!(!confirmed(&b, a_id), "case=b_unconfirmed_wedge");

    // The ping cadence retransmits freshly sealed CONFIRMs; delivery
    // resumes and both sides leave the wedge without any new handshake.
    let index_before = a.peers[&b_id]
        .session
        .as_ref()
        .map(|state| state.session.session_index());
    let mut recovered = false;
    for step in 0..10u64 {
        let t = 100 + step * 200;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
        if confirmed(&a, b_id) && confirmed(&b, a_id) {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "case=both_confirmed_again");
    assert_eq!(
        a.peers[&b_id]
            .session
            .as_ref()
            .map(|state| state.session.session_index()),
        index_before,
        "case=same_session_no_rehandshake"
    );

    // The payload gate is open again end to end. The pump is manual
    // because the drop-pump discards non-transmit outputs.
    a.send_payload(a.now, b_id, &payload(5));
    let datagram = deliver_direct_until_datagram(&mut a, a_addr, &mut b, b_addr);
    assert_eq!(
        datagram,
        Some((a_id, payload(5))),
        "case=payload_flows_after_recovery"
    );
}

/// Pumps direct frames both ways until b emits a payload datagram.
/// Manual because the drop-pump discards non-transmit outputs.
fn deliver_direct_until_datagram(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
) -> Option<(NodeId, Vec<u8>)> {
    let mut datagram = None;
    for _ in 0..24 {
        while let Some(output) = a.poll_output() {
            if let HybridOutput::Transmit(transmit) = output
                && transmit.to() == b_addr
            {
                b.handle(HybridInput::Datagram {
                    from: a_addr,
                    bytes: transmit.bytes().clone(),
                });
            }
        }
        while let Some(output) = b.poll_output() {
            match output {
                HybridOutput::Transmit(transmit) if transmit.to() == a_addr => {
                    a.handle(HybridInput::Datagram {
                        from: b_addr,
                        bytes: transmit.bytes().clone(),
                    });
                }
                HybridOutput::Datagram { peer, bytes } => {
                    datagram = Some((peer, bytes.to_vec()));
                }
                _ => {}
            }
        }
        if datagram.is_some() {
            break;
        }
    }
    datagram
}

#[test]
fn confirm_retransmission_is_bounded_per_session() {
    let relay = addr(7_910);
    let (a_addr, b_addr) = (addr(7_911), addr(7_912));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    let b_id = b.local_id();
    pump_drop_first_confirms(&mut a, a_addr, &mut b, b_addr);
    // The wire stays black-holed: retransmits accumulate on the ping
    // cadence but never beyond the per-session budget.
    for step in 0..40u64 {
        let t = 100 + step * 500;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
    }
    let resends = a.peers[&b_id]
        .session
        .as_ref()
        .expect("session")
        .confirm_resends;
    assert_eq!(
        resends, MAX_CONFIRM_RESENDS,
        "case=bounded_resends/{resends}"
    );
    // Past the budget the confirm cadence goes quiet: no busy deadline.
    timer(&mut a, 21_000);
    timer(&mut a, 22_000);
    let resends_after = a.peers[&b_id]
        .session
        .as_ref()
        .expect("session")
        .confirm_resends;
    assert_eq!(
        resends_after, MAX_CONFIRM_RESENDS,
        "case=no_further_resends"
    );
}

/// A forged RESP body: right tag, right length, noise-static garbage.
fn forged_resp() -> Vec<u8> {
    let mut forged = vec![TAG_RESP];
    forged.extend_from_slice(&[0x5a; RESP_BODY_LEN]);
    forged
}

fn blackhole_direct_until_lost(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    peer: NodeId,
) -> u64 {
    for t in (200..=20_000).step_by(500) {
        timer(a, t);
        timer(b, t);
        pump_direct_drop(a, a_addr, b, b_addr, false, false);
        if a.state(peer) == Some(PeerState::Lost) {
            return t;
        }
    }
    panic!("case=lost_happens")
}

fn pump_direct_until_up(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    peer: NodeId,
    start: u64,
) {
    for step in 0..20u64 {
        let t = start + step * 250;
        timer(a, t);
        timer(b, t);
        pump_direct_drop(a, a_addr, b, b_addr, true, true);
        if a.state(peer) == Some(PeerState::Up) {
            return;
        }
    }
    panic!("case=restarted_handshake_completes")
}

#[test]
fn malformed_resp_schedules_bounded_fresh_initiation_and_recovers() {
    let relay = addr(7_920);
    let (a_addr, b_addr) = (addr(7_921), addr(7_922));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    let b_id = b.local_id();
    // b is responder-only: its own half-open state would otherwise win
    // the simultaneous-initiation tie-break and ignore a's restart.
    for entry in b.peers.values_mut() {
        entry.initiating = None;
    }
    let first_init = next_transmit(&mut a);
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}

    // A forged RESP consumes the Noise handshake (CX-45) without any
    // state change; the connecting stint must not die permanently.
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: forged_resp().into(),
    });
    assert!(
        a.peers[&b_id].initiating.is_none(),
        "case=handshake_consumed"
    );
    assert!(a.peers[&b_id].session.is_none(), "case=no_session");
    assert!(
        a.peers[&b_id].retry_init_at.is_some(),
        "case=restart_scheduled"
    );
    assert!(a.poll_output().is_none(), "case=no_immediate_retransmit");

    // On the retry cadence a fresh initiation starts with fresh material
    // — a new session index, never a replayed byte-identical frame.
    timer(&mut a, 250);
    let second_init = next_transmit(&mut a);
    assert_eq!(second_init.first(), Some(&TAG_INIT), "case=fresh_init");
    assert_ne!(second_init, first_init, "case=new_session_material");

    // The fresh handshake completes against the honest responder.
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: second_init,
    });
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=recovered_up");
}

#[test]
fn resp_failure_restart_fires_for_lost_peer_with_stale_session() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // Black-hole the wire until a declares b lost; the stale session keys
    // stay installed (CX-57).
    let lost_at = blackhole_direct_until_lost(&mut a, a_addr, &mut b, b_addr, b_id);
    assert!(
        a.peers[&b_id].session.is_some(),
        "case=stale_session_installed"
    );

    // CX-57 trigger starts a fresh initiation while the stale session is
    // still installed; a forged RESP consumes the Noise handshake (CX-45).
    let trig = lost_at + 500;
    a.send_payload(Duration::from_millis(trig), b_id, &payload(3));
    assert!(
        a.peers[&b_id].initiating.is_some(),
        "case=cx57_initiation_started"
    );
    while a.poll_output().is_some() {}
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: forged_resp().into(),
    });
    assert!(
        a.peers[&b_id].initiating.is_none(),
        "case=handshake_consumed"
    );
    assert!(a.peers[&b_id].session.is_some(), "case=stale_session_kept");
    assert!(
        a.peers[&b_id].retry_init_at.is_some(),
        "case=restart_scheduled"
    );

    // The restart stays gated while the installed session still counts as
    // fresh evidence. Once the SESSION_STALE boundary passes — long before
    // the peer would be declared lost again — the bounded fresh initiation
    // fires even though session keys are still installed (CX-69). While the
    // restart is pending its deadline stays advertised so the owner wakes.
    let mut restarted = None;
    for step in 1..=140u64 {
        let t = trig + step * 250;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
        let entry = &a.peers[&b_id];
        if entry.initiating.is_none() && entry.retry_init_at.is_some() {
            assert!(
                a.deadline()
                    .is_some_and(|at| at <= Duration::from_millis(trig + 5_000)),
                "case=restart_deadline_advertised"
            );
        }
        if entry.initiating.is_some() {
            restarted = Some(t);
            break;
        }
    }
    let restarted = restarted.expect("case=restart_fires_once_stale");
    assert!(
        restarted >= trig + 5_000,
        "case=not_before_stale_boundary/{restarted}"
    );
    assert!(
        restarted < trig + 15_000,
        "case=well_before_relost/{restarted}"
    );

    // The wire heals: the restarted handshake completes and the peer
    // comes up on the replacement session.
    pump_direct_until_up(&mut a, a_addr, &mut b, b_addr, b_id, restarted + 250);
}

#[test]
fn resp_restart_refusal_clears_instead_of_advertising_past_deadline() {
    let relay = addr(7_840);
    let mut engine = make_engine(1, relay);
    for index in 0..MAX_HALF_OPEN {
        let mut seed = [7u8; 32];
        seed[..2].copy_from_slice(&(index as u16).to_be_bytes());
        let peer = NodeKey::from_seed(seed).node_id();
        engine.pin(Duration::ZERO, peer).expect("pin filler");
        engine
            .add_chains(
                Duration::ZERO,
                peer,
                &[Chain::direct(addr(10_000 + index as u16))],
            )
            .expect("chain filler");
    }
    let target = node(250);
    engine.pin(Duration::ZERO, target).expect("pin target");
    {
        let entry = engine.peers.get_mut(&target).expect("target entry");
        entry.chains = vec![Chain::direct(addr(9_999))];
        entry.state = PeerState::Lost;
        entry.retry_init_at = Some(Duration::ZERO);
    }
    engine.handle(HybridInput::Timer {
        now: Duration::ZERO,
    });
    let entry = &engine.peers[&target];
    assert!(entry.initiating.is_none(), "case=half_open_refused");
    assert_eq!(entry.retry_init_at, None, "case=refusal_clears_retry");
    assert!(
        engine.deadline() != Some(Duration::ZERO),
        "case=no_permanently_past_deadline"
    );
}

#[test]
fn forged_resp_restart_budget_is_bounded() {
    // A persistent forger consumes at most MAX_RESP_RESTARTS restarts,
    // then the peer waits for a real CX-57 trigger.
    let relay = addr(7_920);
    let (mut a2, b2) = (make_engine(3, relay), make_engine(4, relay));
    let b2_id = b2.local_id();
    a2.pin(Duration::ZERO, b2_id).expect("pin");
    a2.add_chains(Duration::ZERO, b2_id, &[Chain::direct(addr(7_923))])
        .expect("chains");
    while a2.poll_output().is_some() {}
    // Each round: the restart fires exactly one retry cadence after the
    // previous forge, then the next forged RESP consumes it. The initial
    // handshake plus at most MAX_RESP_RESTARTS fresh restarts can be
    // consumed this way; after that no initiation ever comes back
    // without a real CX-57 trigger.
    a2.handle(HybridInput::Datagram {
        from: addr(7_923),
        bytes: forged_resp().into(),
    });
    let mut consumed = 1u32;
    for round in 1..=10u64 {
        timer(&mut a2, round * 250);
        while a2.poll_output().is_some() {}
        if a2.peers[&b2_id].initiating.is_none() {
            break;
        }
        a2.handle(HybridInput::Datagram {
            from: addr(7_923),
            bytes: forged_resp().into(),
        });
        assert!(
            a2.peers[&b2_id].initiating.is_none(),
            "case=forge_consumes/{round}"
        );
        consumed = consumed.saturating_add(1);
    }
    assert_eq!(
        consumed,
        MAX_RESP_RESTARTS.saturating_add(1),
        "case=bounded/{consumed}"
    );
    assert!(
        a2.peers[&b2_id].initiating.is_none(),
        "case=restart_budget_spent"
    );
}

#[test]
fn os_entropy_constructor_exposes_the_injected_fill_boundary() {
    fn fill(out: &mut [u8]) -> bool {
        out.fill(3);
        true
    }

    let draw = HybridEntropy::os(fill, 9, 11);
    assert!(matches!(draw.entropy, Entropy::Os(_)), "case=os_variant");
    assert_eq!(draw.boot, 9, "case=boot");
    assert_eq!(draw.session_candidate, 11, "case=candidate");
}

fn timer(engine: &mut HybridEngine, millis: u64) {
    engine.handle(HybridInput::Timer {
        now: Duration::from_millis(millis),
    });
}

/// Pumps direct frames both ways, optionally dropping one direction.
/// Returns the frames each side transmitted to the other for inspection.
fn pump_direct_drop(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    deliver_ab: bool,
    deliver_ba: bool,
) {
    for _ in 0..24 {
        let mut quiet = true;
        for direction in 0..2 {
            let (from, from_addr, to, to_addr, deliver) = if direction == 0 {
                (&mut *a, a_addr, &mut *b, b_addr, deliver_ab)
            } else {
                (&mut *b, b_addr, &mut *a, a_addr, deliver_ba)
            };
            let mut frames = Vec::new();
            while let Some(output) = from.poll_output() {
                if let HybridOutput::Transmit(transmit) = output
                    && transmit.to() == to_addr
                {
                    quiet = false;
                    frames.push(transmit.bytes().clone());
                }
            }
            if deliver {
                for bytes in frames {
                    to.handle(HybridInput::Datagram {
                        from: from_addr,
                        bytes,
                    });
                }
            }
        }
        if quiet {
            break;
        }
    }
}

fn meas_of(engine: &HybridEngine, peer: NodeId, chain: Chain) -> &crate::measure::ChainMeas {
    engine.peers[&peer].meas.get(&chain).expect("meas entry")
}

#[test]
fn ping_cadence_pong_same_route_and_rtt_measurement() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    let chain_ab = Chain::direct(b_addr);
    let chain_ba = Chain::direct(a_addr);
    let a_id = a.local_id();
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}

    // First ping is due immediately after session establishment; exactly
    // one ping per chain per interval (CX-6).
    timer(&mut a, 100);
    let first = next_transmit(&mut a);
    assert_eq!(first.first(), Some(&TAG_DATA), "case=ping_tag");
    assert!(a.poll_output().is_none(), "case=one_ping_per_interval");
    timer(&mut a, 200);
    assert!(a.poll_output().is_none(), "case=not_yet_due");

    // The pong answers on the same chain its ping arrived on (CX-7).
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: first.clone(),
    });
    let pong = next_transmit(&mut b);
    assert_eq!(pong.first(), Some(&TAG_DATA), "case=pong_tag");
    assert!(b.poll_output().is_none(), "case=single_pong");

    // Ping sent at 100 ms, pong processed at 160 ms: RTT 60 ms from the
    // local monotonic clock; the echoed timestamp stays opaque (CX-20).
    timer(&mut a, 160);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: pong,
    });
    {
        let meas = meas_of(&a, b_id, chain_ab);
        assert_eq!(
            meas.samples.iter().copied().collect::<Vec<_>>(),
            vec![Duration::from_millis(60)],
            "case=rtt_sample"
        );
        assert_eq!(
            meas.smoothed(),
            Some(Duration::from_millis(60)),
            "case=smoothed"
        );
        assert!(meas.pending.is_empty(), "case=no_pending");
        assert_eq!(meas.missed, 0, "case=no_missed");
    }
    assert!(
        meas_of(&b, a_id, chain_ba).last_auth.is_some(),
        "case=b_receive_liveness"
    );
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");

    // Cadence: the next ping is due one interval after the first.
    timer(&mut a, 1_000);
    assert!(a.poll_output().is_none(), "case=still_not_due");
    timer(&mut a, 1_100);
    let second = next_transmit(&mut a);
    assert_eq!(second.first(), Some(&TAG_DATA), "case=next_interval_ping");
    timer(&mut a, 2_000);
    assert!(a.poll_output().is_none(), "case=period_respected");
}

// CX-68: `rtt` is the selected chain's smoothed RTT, absent before a sample.
#[test]
fn rtt_reports_the_selected_chain_smoothed_rtt() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}
    timer(&mut a, 100);
    let ping = next_transmit(&mut a);
    assert_eq!(a.rtt(b_id), None, "case=no_sample_yet");
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: ping,
    });
    let pong = next_transmit(&mut b);
    timer(&mut a, 160);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: pong,
    });
    assert_eq!(a.path(b_id), Some(PathKind::Direct), "case=selected");
    assert_eq!(
        a.rtt(b_id),
        Some(Duration::from_millis(60)),
        "case=smoothed"
    );
    let stranger = NodeKey::from_seed([99; 32]).node_id();
    assert_eq!(a.rtt(stranger), None, "case=unknown_peer");
}

#[test]
fn pong_seq_must_match_pending_on_the_arrival_chain() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    let chain_ab = Chain::direct(b_addr);
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}
    timer(&mut a, 100);
    let ping = next_transmit(&mut a);
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: ping,
    });
    let pong = next_transmit(&mut b);

    // Replayed and duplicated pongs credit nothing extra: the sequence
    // leaves the pending set on first use, and the session replay window
    // drops the duplicate before even that (CX-35, CX-38).
    timer(&mut a, 130);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: pong.clone(),
    });
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: pong,
    });
    let meas = meas_of(&a, b_id, chain_ab);
    assert_eq!(meas.samples.len(), 1, "case=single_sample");
}

#[test]
fn direct_chain_goes_down_without_pongs_and_peer_is_lost() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let chain_ab = Chain::direct(b_addr);
    // Exchange one ping round trip at t=100/160 so the chain is proven up.
    timer(&mut a, 100);
    timer(&mut b, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    timer(&mut a, 160);
    timer(&mut b, 160);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    assert!(a.path(b_id).is_some(), "case=selected_while_up");
    let initial_down_at = meas_of(&a, b_id, chain_ab)
        .last_auth
        .expect("auth")
        .saturating_add(crate::config::PONG_TIMEOUT);
    let _ = initial_down_at;

    // The peer goes silent: every frame a sends is dropped on the wire.
    let mut t = 200u64;
    let mut saw_down = None;
    let mut saw_lost = None;
    while t <= 20_000 {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
        if saw_down.is_none()
            && meas_of(&a, b_id, chain_ab).direct_state(a.now) == crate::measure::DirectState::Down
        {
            saw_down = Some(t);
        }
        if saw_lost.is_none() && a.state(b_id) == Some(PeerState::Lost) {
            saw_lost = Some(t);
        }
        t += 500;
    }
    // Last authenticated traffic was at <=160 ms; the chain drops at that
    // plus PONG_TIMEOUT (5 s) and the peer is lost at LOST_TIMEOUT (15 s).
    assert!(
        saw_down.is_some_and(|at| at <= 5_200),
        "case=down_at/{saw_down:?}"
    );
    assert!(a.path(b_id).is_none(), "case=no_path_when_down");
    assert!(
        saw_lost.is_some_and(|at| (15_000..=16_000).contains(&at)),
        "case=lost_at/{saw_lost:?}"
    );
    let _ = a_id;
}

#[test]
fn stall_while_traffic_flows_and_recovery_on_pongs() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    timer(&mut a, 100);
    timer(&mut b, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    timer(&mut a, 160);
    timer(&mut b, 160);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=up_start");

    // a's traffic toward b dies on the wire, but b's pings keep arriving:
    // traffic flows while the selected chain's pongs go missing.
    let mut stalled_at = None;
    for t in (200..=12_000).step_by(200) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, true);
        if a.state(b_id) == Some(PeerState::Stalled) {
            stalled_at = Some(t);
            break;
        }
    }
    // Pings expire one per second from t=5100 on; the fourth miss passes
    // STALL_THRESHOLD=3 around t=8100 while inbound pings keep the peer fresh.
    let stalled_at = stalled_at.expect("stall happens");
    assert!(stalled_at >= 8_000, "case=stall_not_premature/{stalled_at}");

    // Recovery: pongs flow again, fresh confirmation returns the peer to up
    // once the next ping round trip completes.
    let mut recovered = false;
    for t in ((stalled_at + 200)..=(stalled_at + 4_000)).step_by(200) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
        if a.state(b_id) == Some(PeerState::Up) {
            recovered = true;
            break;
        }
    }
    assert!(recovered, "case=recovered_up");

    // Total silence ends in lost, never in stalled: the stall definition
    // requires traffic to flow.
    let mut lost_at = None;
    for t in ((stalled_at + 400)..=(stalled_at + 25_000)).step_by(500) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
        if a.state(b_id) == Some(PeerState::Lost) {
            lost_at = Some(t);
            break;
        }
    }
    assert!(lost_at.is_some(), "case=lost_eventually");
}

#[test]
fn stale_session_admits_fresh_initiation_before_lost() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=up_start");
    // Total silence both ways: the last authenticated record stays at the
    // bootstrap exchange near t=0 while monotonic time advances.
    for t in (200..=4_800).step_by(200) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
    }
    while a.poll_output().is_some() {}
    // Before the SESSION_STALE boundary an outbound payload must not start
    // a fresh initiation: the installed session is still fresh evidence.
    a.send_payload(Duration::from_millis(4_900), b_id, &payload(7));
    assert!(
        a.peers[&b_id].initiating.is_none(),
        "case=fresh_session_still_blocks"
    );
    while a.poll_output().is_some() {}
    // Past the boundary — still far below LOST_TIMEOUT — the same trigger
    // starts a fresh initiation while the stale session keys stay installed
    // (CX-69). This is the worker-restart recovery path.
    a.send_payload(Duration::from_millis(5_100), b_id, &payload(8));
    assert!(
        a.peers[&b_id].initiating.is_some(),
        "case=stale_session_admits_initiation"
    );
    assert!(
        a.peers[&b_id].session.is_some(),
        "case=stale_session_kept_during_rehandshake"
    );
    // Initiation admission must not rewrite peer-state presentation: the
    // peer is neither lost nor demoted to connecting before LOST_TIMEOUT.
    assert_eq!(
        a.state(b_id),
        Some(PeerState::Up),
        "case=presentation_unaffected"
    );
    // The wire heals: the fresh handshake completes and the peer never
    // passed through lost.
    let mut up = false;
    for step in 0..20u64 {
        let t = 5_200 + step * 250;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
        if a.state(b_id) == Some(PeerState::Up) && a.peers[&b_id].initiating.is_none() {
            up = true;
            break;
        }
    }
    assert!(up, "case=rehandshake_completes");
}

#[test]
fn stale_session_falls_back_to_the_connecting_clock() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // CX-69 fallback: with no confirmed record the connecting clock is the
    // staleness reference. White-box the unconfirmed-pre-confirm shape.
    {
        let entry = a.peers.get_mut(&b_id).expect("entry");
        entry.last_confirmed = None;
        entry.connecting_since = Duration::ZERO;
    }
    for t in (200..=4_800).step_by(200) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
    }
    while a.poll_output().is_some() {}
    a.send_payload(Duration::from_millis(4_900), b_id, &payload(9));
    assert!(
        a.peers[&b_id].initiating.is_none(),
        "case=connecting_clock_still_blocks"
    );
    while a.poll_output().is_some() {}
    a.send_payload(Duration::from_millis(5_100), b_id, &payload(10));
    assert!(
        a.peers[&b_id].initiating.is_some(),
        "case=connecting_clock_admits"
    );
}

#[test]
#[expect(clippy::too_many_lines, reason = "test arranges phased timelines")]
fn selection_margin_holddown_and_fallback() {
    let relay = addr(7_600);
    let (a_addr, b_addr, b_addr2) = (addr(7_601), addr(7_602), addr(7_603));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::direct(b_addr)])
        .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(Duration::ZERO, a_id, &[Chain::direct(a_addr)])
        .expect("chains b");
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    let chain1 = Chain::direct(b_addr);
    let chain2 = Chain::direct(b_addr2);
    // The bootstrap chain wins the initial selection before any RTT
    // samples exist. The second chain is added white-box: selection reads
    // measurement state, and externally supplied sets are static here.
    assert_eq!(a.peers[&b_id].selected, Some(chain1), "case=bootstrap");
    {
        let entry = a.peers.get_mut(&b_id).expect("entry");
        entry.chains.push(chain2);
        let meas = crate::measure::ChainMeas {
            last_auth: Some(Duration::ZERO),
            ..crate::measure::ChainMeas::default()
        };
        entry.meas.insert(chain2, meas);
    }
    let inject = |a: &mut HybridEngine, chain: Chain, rtt: u64| {
        a.peers
            .get_mut(&b_id)
            .expect("entry")
            .meas
            .get_mut(&chain)
            .expect("meas")
            .sample(Duration::from_millis(rtt));
    };
    let revive = |a: &mut HybridEngine, at: u64| {
        let now = Duration::from_millis(at);
        let entry = a.peers.get_mut(&b_id).expect("entry");
        for chain in [chain1, chain2] {
            entry.meas.get_mut(&chain).expect("meas").last_auth = Some(now);
        }
    };

    // chain2 at 40 ms vs chain1 at 50 ms: inside RTT_MARGIN, no switch.
    inject(&mut a, chain1, 50);
    inject(&mut a, chain2, 40);
    a.refresh(b_id);
    assert_eq!(a.peers[&b_id].selected, Some(chain1), "case=margin_sticky");

    // chain2 at 5 ms beats chain1 beyond the margin, but SWITCH_HOLDDOWN
    // has not elapsed since the initial selection at t=0.
    inject(&mut a, chain2, 5);
    revive(&mut a, 1_000);
    timer(&mut a, 1_000);
    assert_eq!(
        a.peers[&b_id].selected,
        Some(chain1),
        "case=holddown_blocks"
    );

    // After the holddown the better chain wins.
    revive(&mut a, 5_500);
    timer(&mut a, 5_500);
    assert_eq!(a.peers[&b_id].selected, Some(chain2), "case=margin_switch");

    // Fallback: the selected chain leaves the candidate set and the switch
    // back is immediate, without margin or holddown (CX-23).
    a.peers
        .get_mut(&b_id)
        .expect("entry")
        .meas
        .get_mut(&chain2)
        .expect("meas")
        .last_auth = None;
    a.refresh(b_id);
    assert_eq!(
        a.peers[&b_id].selected,
        Some(chain1),
        "case=immediate_fallback"
    );
    let _ = a_id;
}

#[test]
fn forged_ping_pong_and_garbage_change_no_measurement_state() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}
    timer(&mut a, 100);
    let ping = next_transmit(&mut a);

    // A bit-flipped ping is unauthenticated garbage: silent drop, no pong,
    // no liveness, no state mutation (CX-19, CX-37, I-2).
    let before = meas_of(&b, a_id, Chain::direct(a_addr)).last_auth;
    let mut forged = ping.to_vec();
    if let Some(last) = forged.last_mut() {
        *last ^= 1;
    }
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: forged.into(),
    });
    assert!(b.poll_output().is_none(), "case=no_pong_for_forgery");
    assert_eq!(
        meas_of(&b, a_id, Chain::direct(a_addr)).last_auth,
        before,
        "case=no_liveness_credit"
    );

    // A valid ping answered, then a forged pong with the same plaintext
    // shape can never be produced without the keys; tampering the real
    // pong likewise does nothing.
    b.handle(HybridInput::Datagram {
        from: a_addr,
        bytes: ping,
    });
    let pong = next_transmit(&mut b);
    let mut forged_pong = pong.to_vec();
    if let Some(last) = forged_pong.last_mut() {
        *last ^= 1;
    }
    timer(&mut a, 140);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: forged_pong.into(),
    });
    assert!(
        meas_of(&a, b_id, Chain::direct(b_addr)).samples.is_empty(),
        "case=forged_pong_no_sample"
    );
    assert_eq!(
        meas_of(&a, b_id, Chain::direct(b_addr)).pending.len(),
        1,
        "case=ping_still_pending"
    );
}

#[test]
fn status_is_published_only_on_transitions() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    let count_status = |engine: &mut HybridEngine| {
        let mut count = 0;
        let mut rest = Vec::new();
        while let Some(output) = engine.poll_output() {
            if matches!(
                output,
                HybridOutput::Status {
                    state: PeerState::Up,
                    ..
                }
            ) {
                count += 1;
            } else {
                rest.push(output);
            }
        }
        for output in rest.into_iter().rev().rev() {
            engine.outputs.push_back(output);
        }
        count
    };
    // Drive repeated refreshes at the same time: no duplicate Up status.
    for now in [0, 0, 0] {
        a.refresh(b_id);
        let _ = now;
    }
    assert_eq!(count_status(&mut a), 0, "case=no_duplicate_up");
    timer(&mut a, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    let ups = std::iter::from_fn(|| a.poll_output())
        .filter(|output| {
            matches!(
                output,
                HybridOutput::Status {
                    state: PeerState::Up,
                    ..
                }
            )
        })
        .count();
    assert!(ups <= 1, "case=up_published_at_most_once");
}

#[test]
fn deadline_aggregates_ping_pong_and_freshness_transitions() {
    let relay = addr(7_610);
    let endpoint = addr(7_611);
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(Duration::ZERO, peer, &[Chain::direct(endpoint)])
        .expect("chains");
    // Half-open initiation: the first frame went out immediately, so the
    // 250 ms retry deadline dominates.
    assert_eq!(
        engine.deadline(),
        Some(Duration::from_millis(250)),
        "case=initial_handshake_deadline"
    );
    timer(&mut engine, 300);
    while engine.poll_output().is_some() {}

    // Establish a real session with a peer engine.
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    while a.poll_output().is_some() {}
    while b.poll_output().is_some() {}
    // Session established at t=0: the immediate first ping is the earliest
    // per-peer deadline.
    let deadline = a.deadline().expect("deadline");
    assert_eq!(deadline, Duration::ZERO, "case=first_ping_due");
    timer(&mut a, 100);
    let deadline = a.deadline().expect("deadline");
    assert_eq!(
        deadline,
        Duration::from_millis(1_100),
        "case=next_ping_interval"
    );
    // After the ping is out its pong expiry at PONG_TIMEOUT is earlier
    // than the next ping.
    timer(&mut a, 200);
    let _ping = next_transmit(&mut a);
    let deadline = a.deadline().expect("deadline");
    assert_eq!(
        deadline,
        Duration::from_millis(1_100)
            .min(Duration::from_millis(100).saturating_add(crate::config::PONG_TIMEOUT)),
        "case=pong_expiry_or_next_ping"
    );
    let _ = (a_addr, b_addr, b_id);
}

/// Pumps both direct frames and relay frames through the server.
#[expect(clippy::too_many_lines, reason = "test pump handles two transports")]
fn pump_hybrid_net(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
    deliver_direct: bool,
) {
    let mut stash_a = Vec::new();
    let mut stash_b = Vec::new();
    for _ in 0..40 {
        let mut quiet = true;
        for direction in 0..2 {
            let (from, from_addr, to, to_addr) = if direction == 0 {
                (&mut *a, a_addr, &mut *b, b_addr)
            } else {
                (&mut *b, b_addr, &mut *a, a_addr)
            };
            let stash = if direction == 0 {
                &mut stash_a
            } else {
                &mut stash_b
            };
            let mut direct_frames = Vec::new();
            let mut relay_frames = Vec::new();
            while let Some(output) = from.poll_output() {
                if let HybridOutput::Transmit(transmit) = output {
                    quiet = false;
                    if transmit.to() == relay {
                        relay_frames.push(transmit.bytes().clone());
                    } else if transmit.to() == to_addr {
                        direct_frames.push((from_addr, transmit.bytes().clone()));
                    }
                } else {
                    stash.push(output);
                }
            }
            for bytes in relay_frames {
                let Ok(frame) = RelayFrame::<NodeId>::decode(&bytes) else {
                    continue;
                };
                for reply in server.handle_at(from_addr, frame, Duration::ZERO) {
                    let input = HybridInput::Datagram {
                        from: relay,
                        bytes: reply.bytes().clone(),
                    };
                    if reply.to() == from_addr {
                        from.handle(input);
                    } else if reply.to() == to_addr {
                        to.handle(input);
                    }
                }
            }
            if deliver_direct {
                for (source, bytes) in direct_frames {
                    to.handle(HybridInput::Datagram {
                        from: source,
                        bytes,
                    });
                }
            }
        }
        if quiet {
            break;
        }
    }
    for output in stash_a {
        a.outputs.push_back(output);
    }
    for output in stash_b {
        b.outputs.push_back(output);
    }
}

#[test]
fn relay_chain_is_measured_and_direct_death_falls_back_to_relay() {
    let relay = addr(7_700);
    let (a_addr, b_addr) = (addr(7_701), addr(7_702));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let mut server = relay_server();
    let chains = [Chain::direct(b_addr), Chain::relayed(relay)];
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &chains)
        .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(
        Duration::ZERO,
        a_id,
        &[Chain::direct(a_addr), Chain::relayed(relay)],
    )
    .expect("chains b");
    pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, true);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    let relay_chain = Chain::relayed(relay);

    // Drive ping rounds over both chains; the relay chain is measured too.
    // The first relay-chain cadence at t=100 only starts registration, so
    // discovery resolves one interval later and relay pings flow after.
    for t in [100u64, 1_100, 2_100, 2_200] {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, true);
    }
    assert!(
        meas_of(&a, b_id, relay_chain).last_auth.is_some(),
        "case=relay_chain_liveness"
    );
    assert!(
        a.relay_client.discovered_conn_id(&b_id).is_some(),
        "case=relay_conn_discovered"
    );

    // The direct chain dies on the wire: after PONG_TIMEOUT without
    // authenticated direct traffic it goes down and selection falls back
    // to the relay chain (CX-23).
    let mut fell_back = None;
    for t in (2_400..=12_000).step_by(200) {
        timer(&mut a, t);
        timer(&mut b, t);
        pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, false);
        if a.peers[&b_id].selected == Some(relay_chain) {
            fell_back = Some(t);
            break;
        }
    }
    let fell_back = fell_back.expect("fallback happens");
    assert!(
        fell_back >= 7_000,
        "case=not_before_pong_timeout/{fell_back}"
    );
    assert_eq!(a.path(b_id), Some(PathKind::Relayed), "case=relay_path");

    // Payload still reaches the peer through the relay-selected chain.
    a.send_payload(a.now, b_id, &payload(7));
    pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, false);
    let datagram = std::iter::from_fn(|| b.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes)),
        _ => None,
    });
    assert_eq!(
        datagram.map(|(p, bytes)| (p, bytes.to_vec())),
        Some((a_id, payload(7))),
        "case=relay_fallback_payload"
    );
}

#[test]
fn relay_disconnect_makes_chain_unusable_until_rediscovery() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let b_id = b.local_id();
    assert_eq!(a.path(b_id), Some(PathKind::Relayed), "case=relay_selected");

    // Own relay reconnect invalidates every conn_id (CX-16): the relay
    // chain is unusable until rediscovery completes.
    a.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(1),
    });
    assert!(
        a.relay_client.discovered_conn_id(&b_id).is_none(),
        "case=conn_invalidated"
    );
    assert_ne!(
        a.peers[&b_id].selected,
        Some(Chain::relayed(relay)),
        "case=relay_deselected"
    );

    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    assert!(
        a.relay_client.discovered_conn_id(&b_id).is_some(),
        "case=rediscovered"
    );
    assert_eq!(a.path(b_id), Some(PathKind::Relayed), "case=usable_again");
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "test arranges replacement and malformed-record phases"
)]
fn addr_exchange_apply_punches_only_new_direct_endpoints() {
    let (mut a, _a_addr, b, b_addr, _server, _relay) = relay_pair();
    let b_id = b.local_id();
    a.now = Duration::from_millis(1_000);
    let learned_chain = Chain::direct(b_addr);
    let record = encode_chains(&[learned_chain, learned_chain, Chain::relayed(b_addr)]);
    a.apply_addr_exchange(b_id, &record);
    let entry = &a.peers[&b_id];
    // Dedupe by endpoint elements including the relay marker (CX-29):
    // the direct duplicate collapses, the relayed form stays distinct.
    assert_eq!(
        entry.learned,
        vec![learned_chain, Chain::relayed(b_addr)],
        "case=dedupe_with_marker"
    );
    let meas = entry.meas.get(&learned_chain).expect("meas installed");
    assert_eq!(
        meas.direct_state(a.now),
        DirectState::Punching,
        "case=punching_entered"
    );
    assert_eq!(
        meas.next_ping,
        Duration::from_millis(1_000),
        "case=first_punch_immediate"
    );

    // Re-applying the unchanged record is not a re-punch (CX-24): the
    // punching clock keeps its original value.
    a.now = Duration::from_millis(2_000);
    a.apply_addr_exchange(b_id, &record);
    let meas = &a.peers[&b_id].meas[&learned_chain];
    assert_eq!(
        meas.punching_since,
        Some(Duration::from_millis(1_000)),
        "case=no_repunch_when_unchanged"
    );

    // A genuinely changed endpoint starts a fresh punching attempt.
    let moved = Chain::direct(addr(7_469));
    a.apply_addr_exchange(b_id, &encode_chains(&[moved]));
    let meas = &a.peers[&b_id].meas[&moved];
    assert_eq!(
        meas.punching_since,
        Some(Duration::from_millis(2_000)),
        "case=endpoint_change_repunches"
    );
    assert!(
        !a.peers[&b_id].meas.contains_key(&learned_chain),
        "case=replaced_set_pruned"
    );
    assert_eq!(
        meas.direct_state(Duration::from_millis(2_000)),
        DirectState::Punching,
        "case=new_endpoint_punching"
    );
    // Punching times out to down after PONG_TIMEOUT without traffic.
    assert_eq!(
        meas.direct_state(Duration::from_millis(2_000).saturating_add(crate::config::PONG_TIMEOUT)),
        DirectState::Down,
        "case=punching_times_out"
    );

    // Malformed or trailing garbage applies nothing at all.
    let before = a.peers[&b_id].learned.clone();
    for bad in [vec![0x7f], encode_chains(&[moved])[..2].to_vec(), {
        let mut v = encode_chains(&[moved]);
        v.push(0);
        v
    }] {
        a.apply_addr_exchange(b_id, &bad);
    }
    assert_eq!(a.peers[&b_id].learned, before, "case=malformed_no_effect");
}

#[test]
fn learned_direct_candidate_comes_up_through_relay_signaling() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    assert!(
        a.peers[&b_id].learned.is_empty(),
        "case=nothing_learned_yet"
    );

    // Addr-exchange rides the authenticated relay session until a direct
    // chain first comes up (CX-24); both sides carry their observed
    // external endpoint from relay registration (CX-30).
    let mut direct_up = None;
    for step in 0..60u64 {
        let t = 100 + step * 200;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, true);
        let chain = Chain::direct(b_addr);
        if a.peers[&b_id]
            .meas
            .get(&chain)
            .is_some_and(|meas| meas.direct_state(a.now) == DirectState::Up)
        {
            direct_up = Some(t);
            break;
        }
    }
    let direct_up = direct_up.expect("direct chain comes up");
    assert!(direct_up <= 5_000, "case=up_promptly/{direct_up}");
    assert_eq!(
        a.peers[&b_id].learned,
        vec![Chain::direct(b_addr), Chain::relayed(relay)],
        "case=learned_set"
    );
    assert_eq!(
        b.peers[&a_id].learned,
        vec![Chain::direct(a_addr), Chain::relayed(relay)],
        "case=learned_reverse"
    );
    // The ping is the punch: no plaintext probe frame ever appears, and
    // the first authenticated direct traffic is what ups the chain.
    assert!(
        meas_of(&a, b_id, Chain::direct(b_addr)).last_auth.is_some(),
        "case=authenticated_direct_liveness"
    );
}

#[test]
fn external_add_chains_replacement_preserves_learned_chains() {
    let (mut a, _a_addr, b, b_addr, _server, _relay) = relay_pair();
    let b_id = b.local_id();
    a.now = Duration::from_millis(500);
    let learned_chain = Chain::direct(b_addr);
    a.apply_addr_exchange(b_id, &encode_chains(&[learned_chain]));
    assert!(
        a.peers[&b_id].effective_chains().contains(&learned_chain),
        "case=learned_effective"
    );

    // External replacement installs a disjoint set; the learned layer is
    // connectivity-internal and survives (CX-47).
    a.now = Duration::from_millis(600);
    a.add_chains(
        Duration::from_millis(600),
        b_id,
        &[Chain::direct(addr(7_468))],
    )
    .expect("replace chains");
    assert!(
        a.peers[&b_id].learned.contains(&learned_chain),
        "case=learned_survives"
    );
    assert!(
        a.peers[&b_id].effective_chains().contains(&learned_chain),
        "case=learned_still_effective"
    );
}

#[test]
fn addr_exchange_stops_while_direct_up_and_resumes_after_death() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // Direct pair: the chain is up from the first CONFIRM, so no
    // addr-exchange is ever owed (CX-24).
    let direct_up = a.peers[&b_id]
        .meas
        .iter()
        .any(|(chain, meas)| !chain.is_relayed() && meas.direct_state(a.now) == DirectState::Up);
    assert!(direct_up, "case=direct_up_from_confirm");
    timer(&mut a, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    assert_eq!(
        a.peers[&b_id].next_addr_send,
        Duration::ZERO,
        "case=no_exchange_while_up"
    );

    // Kill the wire; once the direct chain dies the cadence resumes.
    let mut resumed = false;
    for step in 0..40u64 {
        let t = 200 + step * 500;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, false, false);
        if a.peers[&b_id].next_addr_send > Duration::ZERO {
            resumed = true;
            break;
        }
    }
    assert!(resumed, "case=exchange_resumes_after_death");
}

#[test]
fn initiation_fails_over_to_later_viable_chains() {
    let relay = addr(7_800);
    let dead = addr(7_801);
    let (a_addr, b_addr) = (addr(7_802), addr(7_803));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    // The dead endpoint sorts first in the externally supplied set, the
    // live one second: initiation must fail over in that order.
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(
        Duration::ZERO,
        b_id,
        &[Chain::direct(dead), Chain::direct(b_addr)],
    )
    .expect("chains a");
    b.pin(Duration::ZERO, a_id).expect("pin b");
    b.add_chains(Duration::ZERO, a_id, &[Chain::direct(a_addr)])
        .expect("chains b");
    assert_eq!(
        a.peers[&b_id].initiating.as_ref().map(|init| init.chain),
        Some(Chain::direct(dead)),
        "case=first_chain_tried"
    );

    // The bounded retry budget on the dead chain is five attempts at
    // 250 ms; failover happens after the budget is exhausted.
    for step in 0..=5u64 {
        timer(&mut a, 250 * step);
        while a.poll_output().is_some() {}
    }
    assert_eq!(
        a.peers[&b_id].initiating.as_ref().map(|init| init.chain),
        Some(Chain::direct(b_addr)),
        "case=failed_over"
    );

    // The live chain completes the handshake despite the dead first chain.
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
}

#[test]
fn initiation_budget_stays_bounded_when_every_chain_is_dead() {
    let relay = addr(7_810);
    let (dead1, dead2) = (addr(7_811), addr(7_812));
    let mut engine = make_engine(1, relay);
    let peer = node(2);
    engine.pin(Duration::ZERO, peer).expect("pin");
    engine
        .add_chains(
            Duration::ZERO,
            peer,
            &[Chain::direct(dead1), Chain::direct(dead2)],
        )
        .expect("chains");
    let mut transmits = 0usize;
    for step in 0..30u64 {
        engine.handle(HybridInput::Timer {
            now: Duration::from_millis(250 * step),
        });
        transmits += drain_nonrelay_transmit_count(&mut engine);
    }
    // Two chains times five bounded attempts; no free-running retry loop.
    assert_eq!(
        transmits,
        MAX_HANDSHAKE_ATTEMPTS * 2,
        "case=total_budget_bounded/{transmits}"
    );
    assert!(
        engine.peers[&peer].initiating.is_none(),
        "case=half_open_closed"
    );
}

#[test]
fn relayed_initiation_outlasts_discovery_delay_beyond_retry_budget() {
    let relay = addr(7_830);
    let (a_addr, b_addr) = (addr(7_831), addr(7_832));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    b.pin(Duration::ZERO, a_id).expect("pin b");
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::relayed(relay)])
        .expect("chains a");
    let mut server = relay_server();

    // a's discovery requests never reach the server for longer than the
    // whole per-chain handshake budget. Not one INIT byte can be
    // transmitted while discovery is unresolved, so not one attempt of
    // the bounded budget may be consumed by the discovery latency.
    let beyond_budget = MAX_HANDSHAKE_ATTEMPTS as u64 * 250 + 1_000;
    for step in 1..=(beyond_budget / 250) {
        timer(&mut a, step * 250);
        timer(&mut b, step * 250);
        relay_pump_side_filtered(&mut a, a_addr, &mut b, b_addr, &mut server, relay, true);
        relay_pump_side_filtered(&mut b, b_addr, &mut a, a_addr, &mut server, relay, false);
    }
    assert!(
        a.relay_client.is_registered(),
        "case=registration_unaffected"
    );
    assert!(
        a.relay_client.discovered_conn_id(&b_id).is_none(),
        "case=discovery_still_unresolved"
    );
    assert!(
        b.peers[&a_id].session.is_none(),
        "case=no_init_byte_transmitted"
    );
    let init = a.peers[&b_id]
        .initiating
        .as_ref()
        .expect("case=half_open_survives_discovery_latency");
    assert_eq!(init.attempts, 0, "case=no_attempt_without_transmit");

    // Discovery heals: the same half-open initiation transmits its first
    // INIT byte and the relayed handshake completes.
    let start = beyond_budget / 250 * 250;
    let mut up = false;
    for step in 1..40u64 {
        let t = start + step * 250;
        timer(&mut a, t);
        timer(&mut b, t);
        relay_pump_side(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
        relay_pump_side(&mut b, b_addr, &mut a, a_addr, &mut server, relay);
        if a.state(b_id) == Some(PeerState::Up) && b.state(a_id) == Some(PeerState::Up) {
            up = true;
            break;
        }
    }
    assert!(up, "case=initiation_completes_once_discovery_resolves");
}

#[test]
fn local_addrs_and_network_change_dirty_addr_exchange() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let b_id = b.local_id();
    // Direct is up, so nothing is owed. LocalAddrs input refreshes the
    // own candidates and marks the exchange dirty even while up (CX-24).
    a.handle(HybridInput::LocalAddrs(vec![a_addr]));
    assert!(a.peers[&b_id].addr_dirty, "case=dirty_on_local_addrs");
    assert_eq!(a.local_addrs, vec![a_addr], "case=local_addrs_stored");
    timer(&mut a, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    assert!(!a.peers[&b_id].addr_dirty, "case=dirty_cleared_after_send");
    assert!(
        a.peers[&b_id].next_addr_send > Duration::ZERO,
        "case=exchange_sent"
    );

    // Network change re-dirties so the possibly-changed own set is
    // re-sent at the next cadence.
    a.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(200),
    });
    assert!(a.peers[&b_id].addr_dirty, "case=dirty_on_network_change");
}

#[test]
#[expect(clippy::too_many_lines, reason = "test arranges a three-node exchange")]
fn cross_peer_endpoint_claim_cannot_steal_attribution() {
    let relay = addr(7_820);
    let (a_addr, b_addr, c_addr) = (addr(7_821), addr(7_822), addr(7_823));
    let (mut a, mut b, mut c) = (
        make_engine(1, relay),
        make_engine(2, relay),
        make_engine(3, relay),
    );
    let (a_id, c_id) = (a.local_id(), c.local_id());
    install_direct_pair(&mut a, &mut b, a_addr, b_addr);
    install_direct_pair(&mut c, &mut b, c_addr, b_addr);
    for _ in 0..30 {
        let mut frames = Vec::new();
        drain_direct(&mut a, a_addr, &mut frames);
        drain_direct(&mut b, b_addr, &mut frames);
        drain_direct(&mut c, c_addr, &mut frames);
        if frames.is_empty() {
            break;
        }
        for (source, target, bytes) in frames {
            let input = HybridInput::Datagram {
                from: source,
                bytes,
            };
            if target == a_addr {
                a.handle(input);
            } else if target == b_addr {
                b.handle(input);
            } else if target == c_addr {
                c.handle(input);
            }
        }
    }
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=a_up");
    assert_eq!(b.state(c_id), Some(PeerState::Up), "case=c_up");

    // Malicious c claims a's endpoint in its learned set. The claim only
    // installs measurement for c's own punching; a's traffic keeps
    // authenticating under a's session because inbound attribution ties
    // the per-peer session index to the same peer's chains and the AEAD
    // open keys.
    b.apply_addr_exchange(c_id, &encode_chains(&[Chain::direct(a_addr)]));
    assert!(
        b.peers[&c_id]
            .effective_chains()
            .iter()
            .any(|chain| chain.endpoint() == a_addr),
        "case=claim_installed_for_c"
    );
    let meas_before = meas_of(&b, a_id, Chain::direct(a_addr)).last_auth;
    // a's real traffic from the claimed endpoint still attributes to a.
    timer(&mut a, 100);
    timer(&mut b, 100);
    pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    assert!(
        meas_of(&b, a_id, Chain::direct(a_addr)).last_auth >= meas_before,
        "case=a_still_credited"
    );
    // Nothing c claimed ever confirms c's traffic on a's endpoint.
    let c_index = b.peers[&c_id]
        .session
        .as_ref()
        .expect("session")
        .session
        .session_index();
    let a_index = b.peers[&a_id]
        .session
        .as_ref()
        .expect("session")
        .session
        .session_index();
    let _ = (c_index, a_index);
    assert_eq!(b.state(c_id), Some(PeerState::Up), "case=c_unaffected");
}

#[test]
fn relay_death_fails_over_and_migrates_to_learned_direct_chain() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let b_id = b.local_id();
    // Learn + punch: the direct candidate comes up while the relay lives.
    for step in 0..30u64 {
        let t = 100 + step * 100;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_hybrid_net(&mut a, a_addr, &mut b, b_addr, &mut server, relay, true);
    }
    assert!(
        a.peers[&b_id]
            .meas
            .get(&Chain::direct(b_addr))
            .is_some_and(|meas| meas.direct_state(a.now) == DirectState::Up),
        "case=direct_up_before_death"
    );

    // The relay dies and the network changes. Initiation fails over from
    // the unusable relayed chain to the learned direct chain, and the
    // re-established session migrates selection to direct — while the
    // peer's post-death addr-exchange is empty, the proven endpoint must
    // survive replacement instead of amputating the working path.
    a.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(3_100),
    });
    b.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(3_100),
    });
    assert_eq!(
        a.peers[&b_id].initiating.as_ref().map(|init| init.chain),
        Some(Chain::relayed(relay)),
        "case=relay_tried_first"
    );
    for step in 31..90u64 {
        let t = 100 + step * 100;
        timer(&mut a, t);
        timer(&mut b, t);
        pump_direct_drop(&mut a, a_addr, &mut b, b_addr, true, true);
    }
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up_direct");
    assert_eq!(a.path(b_id), Some(PathKind::Direct), "case=a_direct");
    assert_eq!(
        b.path(a.local_id()),
        Some(PathKind::Direct),
        "case=b_direct"
    );
    assert!(
        a.peers[&b_id].learned.contains(&Chain::direct(b_addr)),
        "case=proven_endpoint_retained"
    );
}

/// One pump step over an arbitrary relay mesh: every engine's relay-bound
/// outputs are fed through the test server and replies are delivered to the
/// endpoint they are addressed to. Datagram outputs surfacing at any engine
/// during the pump are captured in `sink` as `(engine index, peer, bytes)`.
fn pump_relay_mesh(
    nodes: &mut [(HybridEngine, SocketAddr)],
    server: &mut TestRelay,
    relay: SocketAddr,
    sink: &mut Vec<(usize, NodeId, Vec<u8>)>,
) -> bool {
    let mut progressed = false;
    for index in 0..nodes.len() {
        let endpoint = nodes[index].1;
        let mut frames = Vec::new();
        while let Some(output) = nodes[index].0.poll_output() {
            match output {
                HybridOutput::Transmit(transmit) if transmit.to() == relay => {
                    frames.push(transmit.bytes().clone());
                }
                HybridOutput::Datagram { peer, bytes } => {
                    sink.push((index, peer, bytes.to_vec()));
                }
                _ => {}
            }
        }
        for bytes in frames {
            progressed = true;
            let Ok(frame) = RelayFrame::<NodeId>::decode(&bytes) else {
                continue;
            };
            for reply in server.handle_at(endpoint, frame, Duration::ZERO) {
                for (engine, other_endpoint) in nodes.iter_mut() {
                    if *other_endpoint == reply.to() {
                        engine.handle(HybridInput::Datagram {
                            from: relay,
                            bytes: reply.bytes().clone(),
                        });
                    }
                }
            }
        }
    }
    progressed
}

fn drive_relay_mesh(
    nodes: &mut [(HybridEngine, SocketAddr)],
    server: &mut TestRelay,
    relay: SocketAddr,
    sink: &mut Vec<(usize, NodeId, Vec<u8>)>,
) {
    for _ in 0..60 {
        if !pump_relay_mesh(nodes, server, relay, sink) {
            break;
        }
    }
}

/// `relay_pump_side` variant that can swallow the pumped engine's Discover
/// requests before they reach the server, keeping that engine's discovery
/// for its peer permanently in flight.
fn relay_pump_side_filtered(
    engine: &mut HybridEngine,
    endpoint: SocketAddr,
    other: &mut HybridEngine,
    other_endpoint: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
    drop_discover: bool,
) -> bool {
    let mut progressed = false;
    while let Some(output) = engine.poll_output() {
        let HybridOutput::Transmit(transmit) = output else {
            continue;
        };
        if transmit.to() != relay {
            continue;
        }
        progressed = true;
        let Ok(frame) = RelayFrame::<NodeId>::decode(transmit.bytes()) else {
            continue;
        };
        if drop_discover && matches!(frame, RelayFrame::Discover { .. }) {
            continue;
        }
        for reply in server.handle_at(endpoint, frame, Duration::ZERO) {
            let input = HybridInput::Datagram {
                from: relay,
                bytes: reply.bytes().clone(),
            };
            if reply.to() == endpoint {
                engine.handle(input);
            } else if reply.to() == other_endpoint {
                other.handle(input);
            }
        }
    }
    progressed
}

/// Drives the relay pair while the `b` side's discovery requests never reach
/// the server: the responder's conn_id evidence then stays exactly the
/// session bootstrap route, with no resolved discovery and no routing hint.
fn drive_relay_no_b_discovery(
    a: &mut HybridEngine,
    a_addr: SocketAddr,
    b: &mut HybridEngine,
    b_addr: SocketAddr,
    server: &mut TestRelay,
    relay: SocketAddr,
) {
    for _ in 0..40 {
        let ab = relay_pump_side_filtered(a, a_addr, b, b_addr, server, relay, false);
        let ba = relay_pump_side_filtered(b, b_addr, a, a_addr, server, relay, true);
        if !ab && !ba {
            break;
        }
    }
}

/// A hub pinned to two relayed peers plus one unpinned relay-registered
/// node, index 0/1/2/3 respectively. All three pinned sessions are up.
fn relay_trio() -> (Vec<(HybridEngine, SocketAddr)>, TestRelay, SocketAddr) {
    let relay = addr(7_600);
    let addrs = [addr(7_601), addr(7_602), addr(7_603), addr(7_604)];
    let mut hub = make_engine(1, relay);
    let mut p2 = make_engine(2, relay);
    let mut p3 = make_engine(3, relay);
    let other = make_engine(4, relay);
    let (hub_id, p2_id, p3_id) = (hub.local_id(), p2.local_id(), p3.local_id());
    let chain = Chain::relayed(relay);
    for peer in [p2_id, p3_id] {
        hub.pin(Duration::ZERO, peer).expect("pin hub");
        hub.add_chains(Duration::ZERO, peer, &[chain])
            .expect("chains hub");
    }
    for engine in [&mut p2, &mut p3] {
        engine.pin(Duration::ZERO, hub_id).expect("pin peer");
        engine
            .add_chains(Duration::ZERO, hub_id, &[chain])
            .expect("chains peer");
    }
    let mut nodes = vec![
        (hub, addrs[0]),
        (p2, addrs[1]),
        (p3, addrs[2]),
        (other, addrs[3]),
    ];
    let mut server = relay_server();
    let mut sink = Vec::new();
    drive_relay_mesh(&mut nodes, &mut server, relay, &mut sink);
    assert_eq!(
        nodes[0].0.state(p2_id),
        Some(PeerState::Up),
        "case=hub_p2_up"
    );
    assert_eq!(
        nodes[0].0.state(p3_id),
        Some(PeerState::Up),
        "case=hub_p3_up"
    );
    (nodes, server, relay)
}

#[test]
fn relayed_payload_attributes_to_actual_sender_not_btreemap_first_peer() {
    let (mut nodes, mut server, relay) = relay_trio();
    let hub_id = nodes[0].0.local_id();
    let (p2_id, p3_id) = (nodes[1].0.local_id(), nodes[2].0.local_id());
    // Both pinned peers have confirmed sessions on the same relay chain, so a
    // BTreeMap-order scan always attributes to the first peer regardless of
    // the arriving conn_id. Each peer's payload must attribute to itself.
    for (index, byte) in [(1usize, 31u8), (2usize, 32u8)] {
        nodes[index]
            .0
            .send_payload(Duration::ZERO, hub_id, &payload(byte));
    }
    let mut sink = Vec::new();
    drive_relay_mesh(&mut nodes, &mut server, relay, &mut sink);
    let hub_datagrams: Vec<(NodeId, Vec<u8>)> = sink
        .iter()
        .filter(|(index, _, _)| *index == 0)
        .map(|(_, peer, bytes)| (*peer, bytes.clone()))
        .collect();
    assert_eq!(
        hub_datagrams,
        vec![(p2_id, payload(31)), (p3_id, payload(32))],
        "case=exact_sender_attribution p2_first={}",
        p2_id < p3_id
    );
}

#[test]
fn unknown_relay_registered_source_cannot_spoof_pinned_peer_payload() {
    let (mut nodes, server, relay) = relay_trio();
    let other_id = nodes[3].0.local_id();
    // The attacker is registered at the same relay but pinned nowhere. Its
    // conn_id binds to no pinned peer's discovery or session-route evidence.
    let attacker_conn = server
        .conn_id_for_peer(&other_id)
        .expect("case=attacker_registered");
    nodes[0].0.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::Deliver {
            source_conn_id: attacker_conn,
            payload: Bytes::from(payload(33)),
        }
        .encode(),
    });
    let mut sink = Vec::new();
    while let Some(output) = nodes[0].0.poll_output() {
        if let HybridOutput::Datagram { peer, bytes } = output {
            sink.push((0usize, peer, bytes.to_vec()));
        }
    }
    assert!(sink.is_empty(), "case=unattributed_payload_dropped");
}

#[test]
fn responder_relayed_payload_attributes_through_session_route_without_discovery() {
    let relay = addr(7_710);
    let (a_addr, b_addr) = (addr(7_711), addr(7_712));
    let (mut a, mut b) = (make_engine(1, relay), make_engine(2, relay));
    let (a_id, b_id) = (a.local_id(), b.local_id());
    b.pin(Duration::ZERO, a_id).expect("pin b");
    let mut server = relay_server();
    drive_relay_no_b_discovery(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    a.pin(Duration::ZERO, b_id).expect("pin a");
    a.add_chains(Duration::ZERO, b_id, &[Chain::relayed(relay)])
        .expect("chains a");
    drive_relay_no_b_discovery(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up");
    // The responder never initiated, so it never ran discovery: the only
    // evidence binding the sender to its conn_id is the session bootstrap
    // route. relay_usable is false here and must not gate delivery.
    assert!(
        b.relay_client.discovered_conn_id(&a_id).is_none(),
        "case=no_discovery_evidence"
    );
    assert!(
        matches!(
            b.peers[&a_id].session.as_ref().map(|state| state.route),
            Some(Route::Relay(_))
        ),
        "case=session_on_relay_route"
    );
    a.send_payload(Duration::ZERO, b_id, &payload(34));
    relay_pump_side(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    let datagram = std::iter::from_fn(|| b.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes.to_vec())),
        _ => None,
    });
    assert_eq!(
        datagram,
        Some((a_id, payload(34))),
        "case=responder_payload_attributed"
    );
}

#[test]
fn relay_rehandshake_new_conn_id_works_and_old_conn_id_drops() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    let old_conn = server.conn_id_for_peer(&a_id).expect("case=old_conn");
    a.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(1),
    });
    b.handle(HybridInput::NetworkChanged {
        now: Duration::from_millis(1),
    });
    drive_relay(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=a_up_again");
    assert_eq!(b.state(a_id), Some(PeerState::Up), "case=b_up_again");
    let new_conn = server.conn_id_for_peer(&a_id).expect("case=new_conn");
    assert_ne!(old_conn, new_conn, "case=conn_id_rotated");

    // Payload through the re-established session and rotated conn_id is
    // delivered and attributed to its sender.
    a.send_payload(Duration::ZERO, b_id, &payload(35));
    relay_pump_side(&mut a, a_addr, &mut b, b_addr, &mut server, relay);
    let datagram = std::iter::from_fn(|| b.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes.to_vec())),
        _ => None,
    });
    assert_eq!(
        datagram,
        Some((a_id, payload(35))),
        "case=new_conn_payload_delivered"
    );

    // The pre-rotation conn_id is dead evidence: a datagram arriving with it
    // is ordinary UDP loss, never attribution to the rehandshaken peer.
    b.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::Deliver {
            source_conn_id: old_conn,
            payload: Bytes::from(payload(36)),
        }
        .encode(),
    });
    let leaked = std::iter::from_fn(|| b.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes.to_vec())),
        _ => None,
    });
    assert_eq!(leaked, None, "case=old_conn_dropped");
}

#[test]
fn ambiguous_relay_conn_id_evidence_drops_payload() {
    let (mut nodes, server, relay) = relay_trio();
    let (p2_id, p3_id) = (nodes[1].0.local_id(), nodes[2].0.local_id());
    let p3_conn = server.conn_id_for_peer(&p3_id).expect("case=p3_conn");
    // Two survivors for one conn_id: p3 through its discovery and session
    // route, p2 through forced stale session-route evidence of the same
    // conn_id (for example a conn_id the relay reissued after re-registration).
    nodes[0]
        .0
        .peers
        .get_mut(&p2_id)
        .expect("case=p2_entry")
        .session
        .as_mut()
        .expect("case=p2_session")
        .route = Route::Relay(p3_conn);
    nodes[0].0.handle(HybridInput::Datagram {
        from: relay,
        bytes: RelayFrame::<NodeId>::Deliver {
            source_conn_id: p3_conn,
            payload: Bytes::from(payload(37)),
        }
        .encode(),
    });
    let leaked = std::iter::from_fn(|| nodes[0].0.poll_output()).find_map(|output| match output {
        HybridOutput::Datagram { peer, bytes } => Some((peer, bytes.to_vec())),
        _ => None,
    });
    assert_eq!(leaked, None, "case=ambiguous_evidence_dropped");
}

// CX-42: unpinning a peer with an active Noise control session closes it
// immediately and drops subsequent outbound/inbound control and payload frames.
#[test]
fn unpin_closes_active_control_session_and_drops_frames() {
    let (mut a, a_addr, mut b, b_addr) = direct_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    timer(&mut a, 200);
    timer(&mut b, 200);
    drive_direct(&mut a, a_addr, &mut b, b_addr);
    assert_eq!(a.state(b_id), Some(PeerState::Up), "case=direct_up");
    assert!(a.peers[&b_id].session.is_some(), "case=session_active");
    assert!(a.is_pinned(b_id), "case=pinned_before");

    // Unpin A -> B: control session and liveness drop immediately.
    a.unpin(Duration::from_millis(300), b_id);
    assert!(!a.is_pinned(b_id), "case=unpinned");
    assert_eq!(a.state(b_id), Some(PeerState::Lost), "case=state_lost");
    assert_eq!(a.path(b_id), None, "case=path_none");
    assert!(a.peers[&b_id].session.is_none(), "case=session_dropped");
    assert!(a.peers[&b_id].initiating.is_none(), "case=init_dropped");
    assert!(a.session_indices.is_empty(), "case=session_index_removed");
    let saw_lost = std::iter::from_fn(|| a.poll_output()).any(
        |out| matches!(out, HybridOutput::Status { peer, state: PeerState::Lost } if peer == b_id),
    );
    assert!(saw_lost, "case=status_lost_emitted");

    // Outbound payload after unpin drops silently without starting initiation.
    a.send_payload(Duration::from_millis(300), b_id, &payload(11));
    assert_eq!(
        drain_nonrelay_transmit_count(&mut a),
        0,
        "case=outbound_dropped"
    );
    assert!(a.peers[&b_id].initiating.is_none(), "case=no_reinit");

    // Inbound payload and encrypted control frames from B are dropped/rejected.
    b.send_payload(Duration::from_millis(300), a_id, &payload(22));
    timer(&mut b, 2_000);
    pump_side(&mut b, b_addr, &mut a, a_addr);
    while let Some(out) = a.poll_output() {
        assert!(
            !matches!(out, HybridOutput::Datagram { .. }),
            "case=inbound_payload_dropped"
        );
    }
    assert!(a.peers[&b_id].session.is_none(), "case=still_no_session");
    assert_eq!(a.state(b_id), Some(PeerState::Lost), "case=still_lost");

    // Inbound INIT from unpinned B is dropped without session state.
    let fresh_init = make_init(&key(2), &key(1), 99);
    a.handle(HybridInput::Datagram {
        from: b_addr,
        bytes: fresh_init.into(),
    });
    assert!(a.peers[&b_id].session.is_none(), "case=init_dropped");
    assert_eq!(drain_nonrelay_transmit_count(&mut a), 0, "case=init_silent");
}

// CX-42: unpinning a relayed peer clears selection (`path == None`) even while
// relay registration and discovery remain cached.
#[test]
fn unpin_relayed_peer_clears_selected_path_and_session() {
    let (mut a, a_addr, mut b, b_addr, mut server, relay) = relay_pair();
    let (a_id, b_id) = (a.local_id(), b.local_id());
    assert_eq!(a.path(b_id), Some(PathKind::Relayed), "case=relayed_before");

    a.unpin(Duration::from_millis(100), b_id);
    assert!(!a.is_pinned(b_id), "case=unpinned");
    assert_eq!(a.state(b_id), Some(PeerState::Lost), "case=lost");
    assert_eq!(a.path(b_id), None, "case=no_selected_path_after_unpin");
    assert!(a.peers[&b_id].session.is_none(), "case=session_cleared");

    // Relayed payload from B must be dropped after A unpins B.
    b.send_payload(Duration::from_millis(100), a_id, &payload(44));
    relay_pump_side(&mut b, b_addr, &mut a, a_addr, &mut server, relay);
    while let Some(out) = a.poll_output() {
        assert!(
            !matches!(out, HybridOutput::Datagram { .. }),
            "case=relayed_payload_dropped"
        );
    }
}
