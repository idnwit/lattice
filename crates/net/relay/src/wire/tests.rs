use super::*;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};

type Frame = RelayFrame<[u8; 32]>;

fn v4() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(192, 0, 2, 1), 7_000))
}

fn v6() -> SocketAddr {
    SocketAddr::from((Ipv6Addr::LOCALHOST, 65_535))
}

fn frames() -> Vec<(&'static str, Frame, usize)> {
    let payload = Bytes::from_static(b"abc");
    vec![
        (
            "register",
            Frame::Register {
                peer: [1; 32],
                nonce: [2; 32],
                signature: [3; 64],
            },
            129,
        ),
        (
            "challenge_v4",
            Frame::Challenge {
                nonce: [4; 32],
                observed: v4(),
            },
            40,
        ),
        (
            "challenge_v6",
            Frame::Challenge {
                nonce: [4; 32],
                observed: v6(),
            },
            52,
        ),
        (
            "by_worker",
            Frame::ByWorker {
                tag: [5; 16],
                payload: payload.clone(),
            },
            17 + 3,
        ),
        (
            "by_client_v4",
            Frame::ByClient {
                client: v4(),
                payload: payload.clone(),
            },
            8 + 3,
        ),
        (
            "by_client_v6",
            Frame::ByClient {
                client: v6(),
                payload,
            },
            20 + 3,
        ),
    ]
}

#[test]
fn every_message_round_trips_at_its_exact_size() {
    for (case, frame, size) in frames() {
        let bytes = frame.encode();
        assert_eq!(bytes.len(), size, "case={case}");
        assert_eq!(Frame::decode(&bytes), Ok(frame), "case={case}");
        assert!(is_relay_datagram(bytes[0]), "case={case}");
    }
}

#[test]
fn exact_length_messages_reject_cuts_and_trailing_bytes() {
    for (case, frame, _) in frames().into_iter().take(3) {
        let bytes = frame.encode();
        assert_eq!(
            Frame::decode(&bytes[..bytes.len() - 1]),
            Err(RelayWireError::Truncated),
            "case={case}"
        );
        let mut longer = bytes.to_vec();
        longer.push(0);
        assert_eq!(
            Frame::decode(&longer),
            Err(RelayWireError::TrailingBytes),
            "case={case}"
        );
    }
}

#[test]
fn bad_type_family_and_empty_are_refused() {
    assert_eq!(Frame::decode(&[]), Err(RelayWireError::Empty), "case=empty");
    assert_eq!(
        Frame::decode(&[0x02, 0]),
        Err(RelayWireError::UnknownType),
        "case=control_tag"
    );
    assert_eq!(
        Frame::decode(&[TYPE_BY_CLIENT, 9, 0, 0, 0, 0, 0, 0]),
        Err(RelayWireError::BadAddress),
        "case=family"
    );
}

#[test]
fn type_bytes_never_collide_with_peer_datagrams() {
    for byte in 0..=u8::MAX {
        if is_relay_datagram(byte) {
            assert!(byte > 0x03 && byte & 0x40 == 0, "case={byte:#x}");
        }
    }
}
