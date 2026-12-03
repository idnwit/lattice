//! Link frame layouts and malformed input (16-link-handshake.md › Wire).

use super::*;
use crate::{Datagram, classify};

/// Each field filled with its own byte, so a swapped or shifted field shows.
fn init() -> LinkInit {
    LinkInit::new(
        SessionIndex::from_bytes([1, 2, 3, 4]),
        [0xe0; 32],
        [0x5a; 48],
        [0x9a; 60],
        [0x7a; 8],
        [0xa1; 16],
        [0xa2; 16],
    )
}

fn resp() -> LinkResp {
    LinkResp::new(
        SessionIndex::from_bytes([5, 6, 7, 8]),
        SessionIndex::from_bytes([1, 2, 3, 4]),
        [0xe1; 32],
        [0xee; 16],
        [0xb1; 16],
        [0xb2; 16],
    )
}

fn cookie_reply() -> LinkCookieReply {
    LinkCookieReply::new(
        SessionIndex::from_bytes([1, 2, 3, 4]),
        [0xc0; 24],
        [0xc5; 32],
    )
}

fn wire(msg: &LinkMsg<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    msg.encode(&mut out);
    out
}

/// The layout of 16-link-handshake.md › Wire, written out field by field.
fn spec_layout(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// `[0x33][sender 4][ephemeral 32][static 48][payload 60][tag 8][mac1 16][mac2 16]`.
fn init_layout() -> Vec<u8> {
    let parts: [&[u8]; 8] = [
        &[0x33],
        &[1, 2, 3, 4],
        &[0xe0; 32],
        &[0x5a; 48],
        &[0x9a; 60],
        &[0x7a; 8],
        &[0xa1; 16],
        &[0xa2; 16],
    ];
    spec_layout(&parts)
}

/// `[0x34][sender 4][receiver 4][ephemeral 32][empty 16][mac1 16][mac2 16]`.
fn resp_layout() -> Vec<u8> {
    let parts: [&[u8]; 7] = [
        &[0x34],
        &[5, 6, 7, 8],
        &[1, 2, 3, 4],
        &[0xe1; 32],
        &[0xee; 16],
        &[0xb1; 16],
        &[0xb2; 16],
    ];
    spec_layout(&parts)
}

#[test]
fn every_link_frame_has_its_spec_layout() {
    let sealed = [0xd0; 21];
    let data = LinkData::try_new(SessionIndex::from_bytes([9, 9, 9, 9]), 0x0102, &sealed).unwrap();
    let cases: [(&str, LinkMsg<'_>, Vec<u8>, usize); 5] = [
        ("INIT", LinkMsg::Init(init()), init_layout(), 185),
        ("RESP", LinkMsg::Resp(resp()), resp_layout(), 89),
        (
            "COOKIE_REPLY",
            LinkMsg::CookieReply(cookie_reply()),
            spec_layout(&[&[0x36], &[1, 2, 3, 4], &[0xc0; 24], &[0xc5; 32]]),
            61,
        ),
        (
            "DATA",
            LinkMsg::Data(data),
            spec_layout(&[
                &[0x35],
                &[9, 9, 9, 9],
                &[0, 0, 0, 0, 0, 0, 0x01, 0x02],
                &[0xd0; 21],
            ]),
            29 + 5,
        ),
        (
            "UNKNOWN_INDEX",
            LinkMsg::UnknownIndex(SessionIndex::from_bytes([9, 8, 7, 6])),
            vec![0x37, 9, 8, 7, 6],
            5,
        ),
    ];
    for (name, msg, want, len) in cases {
        let got = wire(&msg);
        assert_eq!(got, want, "case={name}");
        assert_eq!(got.len(), len, "case={name}");
        assert_eq!(LinkMsg::decode(&got), Some(msg), "case={name}");
        assert_eq!(classify(&got), Datagram::Peer, "case={name}");
    }
}

#[test]
fn the_size_constants_match_the_wire_table() {
    assert_eq!(
        (
            INIT_LEN,
            RESP_LEN,
            COOKIE_REPLY_LEN,
            DATA_MIN_LEN,
            UNKNOWN_INDEX_LEN
        ),
        (185, 89, 61, 29, 5)
    );
    assert_eq!(wire(&LinkMsg::Init(init())).len(), INIT_LEN);
    assert_eq!(wire(&LinkMsg::Resp(resp())).len(), RESP_LEN);
    assert_eq!(
        wire(&LinkMsg::CookieReply(cookie_reply())).len(),
        COOKIE_REPLY_LEN
    );
}

/// § Wire, invariant 6 (frame sizes): `RESP` and `COOKIE_REPLY` answer an `INIT`,
/// `UNKNOWN_INDEX` a `DATA` of at least 29 bytes (Relay rule 23). The replies `LinkCore`
/// sends are checked in lattice-link (step 3).
#[test]
fn no_link_reply_is_bigger_than_its_request() {
    let init = wire(&LinkMsg::Init(init())).len();
    assert!(wire(&LinkMsg::Resp(resp())).len() <= init);
    assert!(wire(&LinkMsg::CookieReply(cookie_reply())).len() <= init);
    let empty = [0; AEAD_TAG_LEN];
    let data = LinkData::try_new(SessionIndex::from_bytes([0; 4]), 0, &empty).unwrap();
    let unknown = LinkMsg::UnknownIndex(SessionIndex::from_bytes([0; 4]));
    assert!(wire(&unknown).len() <= wire(&LinkMsg::Data(data)).len());
}

#[test]
fn a_truncated_link_frame_is_refused() {
    let empty = [0; AEAD_TAG_LEN];
    let data = LinkData::try_new(SessionIndex::from_bytes([1; 4]), 7, &empty).unwrap();
    let frames = [
        ("INIT", LinkMsg::Init(init())),
        ("RESP", LinkMsg::Resp(resp())),
        ("COOKIE_REPLY", LinkMsg::CookieReply(cookie_reply())),
        ("DATA", LinkMsg::Data(data)),
        (
            "UNKNOWN_INDEX",
            LinkMsg::UnknownIndex(SessionIndex::from_bytes([1; 4])),
        ),
    ];
    for (name, msg) in frames {
        let bytes = wire(&msg);
        for cut in 0..bytes.len() {
            assert_eq!(
                LinkMsg::decode(&bytes[..cut]),
                None,
                "case={name} cut={cut}"
            );
        }
    }
}

#[test]
fn a_data_shorter_than_an_aead_tag_is_refused() {
    let index = SessionIndex::from_bytes([1; 4]);
    assert_eq!(LinkData::try_new(index, 0, &[0; AEAD_TAG_LEN - 1]), None);
    let mut bytes = vec![0x35, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    bytes.extend_from_slice(&[0; AEAD_TAG_LEN - 1]);
    assert_eq!(LinkMsg::decode(&bytes), None);
    bytes.push(0);
    assert_eq!(bytes.len(), DATA_MIN_LEN);
    let Some(LinkMsg::Data(data)) = LinkMsg::decode(&bytes) else {
        panic!("a 29-byte DATA decodes");
    };
    assert_eq!(data.sealed(), &[0; AEAD_TAG_LEN]);
}

/// 01-transport.md › Relay wire format: bytes after the fixed fields of a fixed-size message
/// are ignored.
#[test]
fn bytes_after_a_fixed_link_frame_are_ignored() {
    let frames = [
        ("INIT", LinkMsg::Init(init())),
        ("RESP", LinkMsg::Resp(resp())),
        ("COOKIE_REPLY", LinkMsg::CookieReply(cookie_reply())),
        (
            "UNKNOWN_INDEX",
            LinkMsg::UnknownIndex(SessionIndex::from_bytes([3; 4])),
        ),
    ];
    for (name, msg) in frames {
        let mut bytes = wire(&msg);
        bytes.extend_from_slice(&[0xff; 7]);
        assert_eq!(LinkMsg::decode(&bytes), Some(msg), "case={name}");
    }
}

/// The record after `counter` is everything that follows: a longer `DATA` is a longer record.
#[test]
fn a_data_record_runs_to_the_end_of_the_datagram() {
    let mut bytes = vec![0x35, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0, 1, 0];
    bytes.extend_from_slice(&[0x11; 40]);
    let Some(LinkMsg::Data(data)) = LinkMsg::decode(&bytes) else {
        panic!("DATA decodes");
    };
    assert_eq!(data.receiver(), SessionIndex::from_bytes([1, 2, 3, 4]));
    assert_eq!(data.counter(), 256);
    assert_eq!(data.sealed(), &[0x11; 40]);
}

#[test]
fn other_peer_control_types_are_not_link_frames() {
    for kind in [0x30, 0x31, 0x32, 0x38, 0x3f, 0x00, 0x40] {
        let mut bytes = vec![kind];
        bytes.extend_from_slice(&[0; INIT_LEN]);
        assert_eq!(LinkMsg::decode(&bytes), None, "case={kind:#04x}");
    }
    assert_eq!(LinkMsg::decode(&[]), None);
}

#[test]
fn init_fields_read_back() {
    let m = init();
    assert_eq!(m.sender(), SessionIndex::from_bytes([1, 2, 3, 4]));
    assert_eq!(m.sender().to_bytes(), [1, 2, 3, 4]);
    assert_eq!(m.ephemeral(), &[0xe0; 32]);
    assert_eq!(m.sealed_static(), &[0x5a; 48]);
    assert_eq!(m.sealed_payload(), &[0x9a; 60]);
    assert_eq!(m.tag(), &[0x7a; 8]);
    assert_eq!((m.mac1(), m.mac2()), (&[0xa1; 16], &[0xa2; 16]));
    let r = resp();
    assert_eq!(
        (r.sender(), r.receiver()),
        (
            SessionIndex::from_bytes([5, 6, 7, 8]),
            SessionIndex::from_bytes([1, 2, 3, 4])
        )
    );
    assert_eq!(
        (r.ephemeral(), r.sealed_empty()),
        (&[0xe1; 32], &[0xee; 16])
    );
    assert_eq!((r.mac1(), r.mac2()), (&[0xb1; 16], &[0xb2; 16]));
    let c = cookie_reply();
    assert_eq!(c.receiver(), SessionIndex::from_bytes([1, 2, 3, 4]));
    assert_eq!((c.nonce(), c.sealed_cookie()), (&[0xc0; 24], &[0xc5; 32]));
}
