use super::*;

fn peer(byte: u8) -> [u8; 32] {
    [byte; 32]
}

fn endpoint() -> SocketAddr {
    "192.0.2.10:7400".parse().unwrap()
}

fn cases() -> Vec<RelayFrame<[u8; 32]>> {
    vec![
        RelayFrame::ConnectHello { peer: peer(1) },
        RelayFrame::ConnectChallenge { nonce: [5; 32] },
        RelayFrame::ConnectProof {
            peer: peer(1),
            nonce: [5; 32],
            signature: [6; 64],
        },
        RelayFrame::ConnectAccept {
            conn_id: 7,
            observed: endpoint(),
        },
        RelayFrame::ConnectReject {
            reason: ConnectRejectReason::InvalidProof,
        },
        RelayFrame::Discover { target: peer(2) },
        RelayFrame::Discovery {
            target: peer(2),
            result: DiscoveryResult::Found { conn_id: 8 },
        },
        RelayFrame::Discovery {
            target: peer(3),
            result: DiscoveryResult::NotFound,
        },
        RelayFrame::Forward {
            dest_conn_id: 8,
            payload: Bytes::from_static(b"\0\xffopaque"),
        },
        RelayFrame::Deliver {
            source_conn_id: 7,
            payload: Bytes::from_static(b"\0\xffopaque"),
        },
        RelayFrame::Refresh { conn_id: 7 },
    ]
}

#[test]
fn every_frame_roundtrips() {
    for frame in cases() {
        assert_eq!(
            RelayFrame::decode(&frame.encode()).unwrap(),
            frame,
            "case=roundtrip"
        );
    }
}

#[test]
fn malformed_truncated_and_unknown_inputs_are_rejected() {
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(&[]).unwrap_err(),
        RelayWireError::Malformed,
        "case=empty"
    );
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(&[0xff]).unwrap_err(),
        RelayWireError::UnknownType,
        "case=unknown"
    );
    for frame in cases() {
        let encoded = frame.encode();
        for len in [1, encoded.len().saturating_sub(1)] {
            assert!(
                RelayFrame::<[u8; 32]>::decode(&encoded[..len]).is_err(),
                "case=truncated len={len}"
            );
        }
        let mut trailing = encoded.to_vec();
        trailing.push(0);
        assert!(
            RelayFrame::<[u8; 32]>::decode(&trailing).is_err(),
            "case=trailing"
        );
    }
}

#[test]
fn challenge_and_proof_lengths_are_exact() {
    // A nonce one byte short or long never decodes: exact 32/64-byte
    // shapes are wire-enforced, not engine policy.
    let mut short = vec![CONNECT_CHALLENGE];
    short.extend_from_slice(&[0; 31]);
    assert!(
        RelayFrame::<[u8; 32]>::decode(&short).is_err(),
        "case=short_nonce"
    );
    let mut long = vec![CONNECT_CHALLENGE];
    long.extend_from_slice(&[0; 33]);
    assert!(
        RelayFrame::<[u8; 32]>::decode(&long).is_err(),
        "case=long_nonce"
    );
    let mut proof = RelayFrame::ConnectProof {
        peer: peer(1),
        nonce: [5; 32],
        signature: [6; 64],
    }
    .encode()
    .to_vec();
    proof.truncate(proof.len() - 1);
    assert!(
        RelayFrame::<[u8; 32]>::decode(&proof).is_err(),
        "case=short_signature"
    );
}

#[test]
fn invalid_peer_and_enum_values_are_rejected() {
    let mut encoded = RelayFrame::Discover { target: peer(4) }.encode().to_vec();
    encoded[4] = 31;
    encoded.truncate(1 + 4 + 31);
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(&encoded).unwrap_err(),
        RelayWireError::InvalidPeer,
        "case=invalid_peer"
    );
    assert_eq!(
        RelayFrame::<[u8; 32]>::decode(&[CONNECT_REJECT, 99]).unwrap_err(),
        RelayWireError::Malformed,
        "case=bad_reject"
    );
    assert_eq!(
        RelayWireError::InvalidPeer.code(),
        "relay_wire.invalid_peer",
        "case=code"
    );
}

#[test]
fn ipv6_endpoints_roundtrip_with_scope_metadata() {
    let observed: SocketAddr = "[2001:db8::1]:9999".parse().unwrap();
    let frame: RelayFrame<[u8; 32]> = RelayFrame::ConnectAccept {
        conn_id: 1,
        observed,
    };
    assert_eq!(RelayFrame::decode(&frame.encode()).unwrap(), frame);
}
