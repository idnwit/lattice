//! `CANDIDATES` wire form and signature (13-path-control.md, rules 27, 32–33; invariants
//! 7 and 9).

use super::*;
use lattice_key::SecretKeyBytes;

fn key(seed: u8) -> NodeKey {
    NodeKey::from_secret(SecretKeyBytes::new([seed; 32]))
}

fn v4(a: [u8; 4], port: u16) -> SocketAddr {
    SocketAddr::from((a, port))
}

fn two() -> Candidates {
    Candidates::try_new(vec![v4([203, 0, 113, 5], 0x1234), v4([10, 0, 0, 7], 7)]).expect("valid")
}

fn wire(m: &SignedCandidates) -> Vec<u8> {
    let mut out = Vec::new();
    m.encode(&mut out);
    out
}

/// Rule 27: the bytes of a two-address list, and what decode refuses.
#[test]
fn candidates_have_their_wire_form() {
    let dst = key(2).node_id();
    let m = SignedCandidates::sign(&key(1), dst, 0x0102_0304_0506_0708, two());
    let bytes = wire(&m);
    let mut want = vec![0x32];
    want.extend_from_slice(dst.as_bytes());
    want.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 2]);
    want.extend_from_slice(&[0; 10]);
    want.extend_from_slice(&[0xff, 0xff, 203, 0, 113, 5, 0x12, 0x34]);
    want.extend_from_slice(&[0; 10]);
    want.extend_from_slice(&[0xff, 0xff, 10, 0, 0, 7, 0, 7]);
    assert_eq!(&bytes[..want.len()], &want[..]);
    assert_eq!(bytes.len(), want.len() + 64, "then the signature");
    assert_eq!(SignedCandidates::decode(&bytes), Some(m.clone()));
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[1, 2, 3]);
    assert_eq!(
        SignedCandidates::decode(&longer),
        Some(m),
        "trailing bytes ignored"
    );
    let short = &bytes[..bytes.len().saturating_sub(1)];
    assert_eq!(SignedCandidates::decode(short), None, "short");
    let mut other = bytes.clone();
    other[0] = 0x31;
    assert_eq!(SignedCandidates::decode(&other), None, "another type");
}

/// Rule 27: more than `MAX_CANDIDATES`, or an address no host listens on, refuses the
/// whole list.
#[test]
fn a_long_list_or_a_bad_address_is_refused() {
    let nine = (1..=9).map(|p| v4([10, 0, 0, 1], p)).collect();
    assert_eq!(Candidates::try_new(nine), None, "case=nine");
    let mut bytes = vec![0x32];
    bytes.extend_from_slice(key(2).node_id().as_bytes());
    bytes.extend_from_slice(&[0; 8]);
    bytes.push(9);
    bytes.extend_from_slice(&[1; 162 + 64]);
    assert_eq!(
        SignedCandidates::decode(&bytes),
        None,
        "case=nine on the wire"
    );
    let bad = [
        ("port 0", v4([10, 0, 0, 1], 0)),
        ("unspecified", v4([0, 0, 0, 0], 9)),
        ("multicast", v4([224, 0, 0, 1], 9)),
        ("broadcast", v4([255, 255, 255, 255], 9)),
        (
            "v6 unspecified",
            SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), 9),
        ),
        ("v6 multicast", "[ff02::1]:9".parse().expect("addr")),
    ];
    for (name, addr) in bad {
        assert_eq!(Candidates::try_new(vec![addr]), None, "case={name}");
    }
}

/// Rule 32, invariant 7: only the signer's key for this receiver opens the list; a zero,
/// foreign or misaddressed signature never does.
#[test]
fn only_the_signer_for_this_receiver_opens_the_list() {
    let (a, b, c) = (key(1), key(2), key(3));
    let m = SignedCandidates::sign(&a, b.node_id(), 7, two());
    assert_eq!(m.open(&a.node_id(), &b.node_id()), Some(&two()));
    assert_eq!(
        m.open(&c.node_id(), &b.node_id()),
        None,
        "case=another signer"
    );
    assert_eq!(
        m.open(&a.node_id(), &c.node_id()),
        None,
        "case=misaddressed"
    );
    let mut unsigned = wire(&m);
    let len = unsigned.len();
    unsigned[len - 64..].fill(0);
    let unsigned = SignedCandidates::decode(&unsigned).expect("decodes");
    assert_eq!(
        unsigned.open(&a.node_id(), &b.node_id()),
        None,
        "case=unsigned"
    );
    let forged = SignedCandidates::sign(&c, b.node_id(), 7, two());
    assert_eq!(
        forged.open(&a.node_id(), &b.node_id()),
        None,
        "case=forged by c"
    );
}

/// Rule 33, invariant 7: the signature covers `dst`, `seq` and every address byte.
#[test]
fn a_signature_covers_every_field() {
    let (a, b) = (key(1), key(2));
    let bytes = wire(&SignedCandidates::sign(&a, b.node_id(), 7, two()));
    let signed = bytes.len() - 64;
    for i in 1..signed {
        let mut flipped = bytes.clone();
        flipped[i] ^= 0x01;
        let opened = SignedCandidates::decode(&flipped)
            .and_then(|m| m.open(&a.node_id(), &b.node_id()).cloned());
        assert_eq!(opened, None, "case=byte {i}");
    }
}
