use super::*;
use crate::RELAY_KEEPALIVE;

fn relay() -> SocketAddr {
    "127.0.0.1:7400".parse().unwrap()
}

/// Test signer: copies the nonce into the signature prefix, so tests can
/// observe exactly which challenge was answered.
fn test_signer(nonce: &[u8; 32]) -> [u8; 64] {
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(nonce);
    signature
}

fn connect<S: crate::RelaySigner>(client: &mut RelayClientEngine<[u8; 32], S>) {
    let out = client.connect(Duration::ZERO);
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=hello_output");
    };
    assert!(
        matches!(
            RelayFrame::<[u8; 32]>::decode(action.bytes()),
            Ok(RelayFrame::ConnectHello { peer }) if peer == [1; 32]
        ),
        "case=hello_frame"
    );
}

/// Feeds a challenge and returns the emitted proof's nonce/signature.
fn answer_challenge<S: crate::RelaySigner>(
    client: &mut RelayClientEngine<[u8; 32], S>,
    nonce: [u8; 32],
) {
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectChallenge { nonce },
        Duration::ZERO,
    );
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=proof_output");
    };
    let Ok(RelayFrame::ConnectProof {
        nonce: proof_nonce,
        signature,
        ..
    }) = RelayFrame::<[u8; 32]>::decode(action.bytes())
    else {
        panic!("case=proof_frame");
    };
    assert_eq!(proof_nonce, nonce, "case=nonce_echoed");
    assert_eq!(&signature[..32], &nonce, "case=signer_called");
}

fn accept<S: crate::RelaySigner>(client: &mut RelayClientEngine<[u8; 32], S>, conn_id: u32) {
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectAccept {
            conn_id,
            observed: relay(),
        },
        Duration::ZERO,
    );
    assert!(
        matches!(out.first(), Some(RelayClientOutput::Registered { .. })),
        "case=registered"
    );
}

type TestClient = RelayClientEngine<[u8; 32], fn(&[u8; 32]) -> [u8; 64]>;

fn registered_client() -> TestClient {
    let mut client =
        RelayClientEngine::new([1; 32], relay(), test_signer as fn(&[u8; 32]) -> [u8; 64]);
    connect(&mut client);
    answer_challenge(&mut client, [7; 32]);
    accept(&mut client, 7);
    client
}

#[test]
fn connect_handshake_is_challenge_response_not_caller_supplied() {
    let mut client = RelayClientEngine::new([1; 32], relay(), test_signer);
    connect(&mut client);
    // No caller nonce/signature anywhere: the signer is only invoked when
    // the relay's challenge arrives.
    answer_challenge(&mut client, [9; 32]);
    accept(&mut client, 3);
    assert_eq!(client.own_conn_id(), Some(3), "case=conn");
    assert_eq!(client.observed_endpoint(), Some(relay()), "case=observed");
}

#[test]
fn retry_retransmits_hello_then_proof() {
    let mut client = RelayClientEngine::new([1; 32], relay(), test_signer);
    connect(&mut client);
    let out = client.tick(crate::RELAY_CONNECT_RETRY);
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=hello_retry");
    };
    assert!(
        matches!(
            RelayFrame::<[u8; 32]>::decode(action.bytes()),
            Ok(RelayFrame::ConnectHello { .. })
        ),
        "case=hello_retransmit"
    );
    answer_challenge(&mut client, [4; 32]);
    let out = client.tick(crate::RELAY_CONNECT_RETRY);
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=proof_retry");
    };
    assert!(
        matches!(
            RelayFrame::<[u8; 32]>::decode(action.bytes()),
            Ok(RelayFrame::ConnectProof { nonce, .. }) if nonce == [4; 32]
        ),
        "case=proof_retransmit"
    );
}

#[test]
fn accept_before_challenge_or_after_reject_is_ignored() {
    let mut client = RelayClientEngine::new([1; 32], relay(), test_signer);
    connect(&mut client);
    // Accept while still awaiting the challenge: no proof was ever sent,
    // so this accept cannot be ours.
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectAccept {
            conn_id: 7,
            observed: relay(),
        },
        Duration::ZERO,
    );
    assert!(out.is_empty(), "case=premature_accept");
    assert!(!client.is_registered(), "case=not_registered");
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectReject {
            reason: ConnectRejectReason::InvalidProof,
        },
        Duration::ZERO,
    );
    assert!(
        matches!(
            out.first(),
            Some(RelayClientOutput::RegistrationRejected { .. })
        ),
        "case=reject_output"
    );
    // After rejection the client is disconnected: stray challenges and
    // accepts install nothing.
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectChallenge { nonce: [5; 32] },
        Duration::ZERO,
    );
    assert!(out.is_empty(), "case=stray_challenge");
    assert!(!client.is_registered(), "case=rejected_not_registered");
}

#[test]
fn challenge_while_disconnected_is_ignored() {
    let mut client = RelayClientEngine::new([1; 32], relay(), test_signer);
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectChallenge { nonce: [1; 32] },
        Duration::ZERO,
    );
    assert!(out.is_empty(), "case=unsolicited_challenge");
    assert!(client.deadline().is_none(), "case=no_deadline");
}

#[test]
fn connect_accepts_own_id_observed_endpoint_and_refresh_is_stable() {
    let mut client = registered_client();
    assert_eq!(client.own_conn_id(), Some(7), "case=conn");
    let out = client.tick(RELAY_KEEPALIVE);
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=refresh_output");
    };
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(action.bytes()).unwrap(),
        RelayFrame::Refresh { conn_id: 7 },
        "case=refresh_stable"
    );
}

#[test]
fn discovery_lifecycle_and_forward_preserve_bytes() {
    let mut client = registered_client();
    let payload = Bytes::from_static(b"\0opaque\xff");
    let out = client.discover([2; 32]);
    assert!(
        matches!(out.first(), Some(RelayClientOutput::Transmit(_))),
        "case=discover"
    );
    let out = client.handle_frame(
        relay(),
        RelayFrame::Discovery {
            target: [2; 32],
            result: DiscoveryResult::Found { conn_id: 9 },
        },
        Duration::ZERO,
    );
    assert!(
        matches!(out.first(), Some(RelayClientOutput::Discovery { .. })),
        "case=resolved"
    );
    let out = client.send_to_conn_id(9, payload.clone());
    let Some(RelayClientOutput::Transmit(action)) = out.first() else {
        panic!("case=forward_output");
    };
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(action.bytes()).unwrap(),
        RelayFrame::Forward {
            dest_conn_id: 9,
            payload,
        },
        "case=forward_bytes"
    );
}

#[test]
fn delivery_maps_conn_id_only_as_routing_evidence() {
    let mut client = registered_client();
    client.discover([2; 32]);
    client.handle_frame(
        relay(),
        RelayFrame::Discovery {
            target: [2; 32],
            result: DiscoveryResult::Found { conn_id: 9 },
        },
        Duration::ZERO,
    );
    let out = client.handle_frame(
        relay(),
        RelayFrame::Deliver {
            source_conn_id: 9,
            payload: Bytes::from_static(b"opaque"),
        },
        Duration::ZERO,
    );
    assert_eq!(
        out.first(),
        Some(&RelayClientOutput::Datagram {
            source_conn_id: 9,
            routing_peer: Some([2; 32]),
            payload: Bytes::from_static(b"opaque"),
        }),
        "case=delivery"
    );
}

#[test]
fn reconnect_invalidates_and_rediscovers_targets() {
    let mut client = registered_client();
    client.discover([2; 32]);
    client.handle_frame(
        relay(),
        RelayFrame::Discovery {
            target: [2; 32],
            result: DiscoveryResult::Found { conn_id: 9 },
        },
        Duration::ZERO,
    );
    client.disconnect();
    assert_eq!(client.own_conn_id(), None, "case=own_invalid");
    assert_eq!(
        client.discovered_conn_id(&[2; 32]),
        None,
        "case=discovery_invalid"
    );
    connect(&mut client);
    answer_challenge(&mut client, [3; 32]);
    let out = client.handle_frame(
        relay(),
        RelayFrame::ConnectAccept {
            conn_id: 11,
            observed: relay(),
        },
        Duration::ZERO,
    );
    assert!(
        out.iter().any(|output| matches!(output, RelayClientOutput::Transmit(action)
            if matches!(RelayFrame::<[u8; 32]>::decode(action.bytes()), Ok(RelayFrame::Discover { .. })))),
        "case=rediscovery"
    );
}

#[test]
fn wrong_relay_unsolicited_discovery_and_zero_ids_are_ignored() {
    let mut client = registered_client();
    let other: SocketAddr = "127.0.0.1:9999".parse().unwrap();
    let out = client.handle_frame(
        other,
        RelayFrame::ConnectChallenge { nonce: [2; 32] },
        Duration::ZERO,
    );
    assert!(out.is_empty(), "case=wrong_relay_challenge");
    // Zero conn_id accepts never register.
    let mut fresh = RelayClientEngine::new([1; 32], relay(), test_signer);
    connect(&mut fresh);
    answer_challenge(&mut fresh, [6; 32]);
    let out = fresh.handle_frame(
        relay(),
        RelayFrame::ConnectAccept {
            conn_id: 0,
            observed: relay(),
        },
        Duration::ZERO,
    );
    assert!(out.is_empty(), "case=zero_conn");
    assert!(!fresh.is_registered(), "case=zero_not_registered");
}

#[test]
fn discovery_target_table_is_bounded() {
    let mut config = RelayClientConfig::new(relay());
    config.max_discovery_targets = 1;
    let mut client = RelayClientEngine::with_config([1; 32], config, test_signer);
    client.discover([2; 32]);
    client.discover([3; 32]);
    assert_eq!(client.discoveries.len(), 1, "case=bounded");
}

#[test]
fn lost_discovery_replies_retransmit_within_budget_then_recover() {
    let mut client = registered_client();
    client.discover([2; 32]);
    // The reply never arrives. Every RELAY_DISCOVERY_RETRY the request is
    // retransmitted, bounded by the per-burst budget — no network change,
    // no caller involvement beyond ticking.
    let mut retransmits = 0usize;
    for step in 1..=10u64 {
        let now = crate::RELAY_DISCOVERY_RETRY
            .checked_mul(step.try_into().unwrap_or(u32::MAX))
            .unwrap_or(Duration::MAX);
        let out = client.tick(now);
        retransmits += out
            .iter()
            .filter(|output| {
                matches!(output, RelayClientOutput::Transmit(action)
                    if matches!(RelayFrame::<[u8; 32]>::decode(action.bytes()), Ok(RelayFrame::Discover { .. })))
            })
            .count();
    }
    assert_eq!(
        retransmits,
        crate::DEFAULT_MAX_DISCOVERY_ATTEMPTS,
        "case=bounded_retransmits/{retransmits}"
    );
    // The spent burst retired to rediscovery-pending instead of wedging
    // in flight: the next caller-driven discover starts a fresh burst.
    let discovers_at_60 = client
        .tick(Duration::from_secs(60))
        .iter()
        .filter(|output| {
            matches!(output, RelayClientOutput::Transmit(action)
                if matches!(RelayFrame::<[u8; 32]>::decode(action.bytes()), Ok(RelayFrame::Discover { .. })))
        })
        .count();
    assert_eq!(discovers_at_60, 0, "case=quiet_after_budget");
    let out = client.discover([2; 32]);
    assert!(
        matches!(out.first(), Some(RelayClientOutput::Transmit(action))
            if matches!(RelayFrame::<[u8; 32]>::decode(action.bytes()), Ok(RelayFrame::Discover { .. }))),
        "case=fresh_burst"
    );
    // A late reply to the fresh burst still resolves, proving recovery
    // with no network change at all.
    let out = client.handle_frame(
        relay(),
        RelayFrame::Discovery {
            target: [2; 32],
            result: DiscoveryResult::Found { conn_id: 9 },
        },
        Duration::from_secs(61),
    );
    assert!(
        matches!(out.first(), Some(RelayClientOutput::Discovery { .. })),
        "case=recovered"
    );
    assert_eq!(
        client.discovered_conn_id(&[2; 32]),
        Some(9),
        "case=resolved"
    );
}

#[test]
fn reply_mid_burst_stops_retransmission() {
    // Recovery mid-burst: a reply arriving after some retransmits stops
    // the retransmission clock immediately.
    let mut client = registered_client();
    client.discover([3; 32]);
    let first_tick = client.tick(crate::RELAY_DISCOVERY_RETRY);
    assert_eq!(first_tick.len(), 1, "case=first_retransmit");
    client.handle_frame(
        relay(),
        RelayFrame::Discovery {
            target: [3; 32],
            result: DiscoveryResult::Found { conn_id: 5 },
        },
        crate::RELAY_DISCOVERY_RETRY,
    );
    assert!(
        client.tick(crate::RELAY_DISCOVERY_RETRY * 2).is_empty(),
        "case=resolved_stops_retry"
    );
}

#[test]
fn deadline_covers_discovery_retransmission() {
    let mut client = registered_client();
    client.discover([2; 32]);
    let deadline = client.deadline().expect("deadline");
    assert_eq!(
        deadline,
        crate::RELAY_DISCOVERY_RETRY,
        "case=discovery_deadline_before_refresh"
    );
}
