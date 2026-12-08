//! `CANDIDATES` record wire form (13-path-control.md, rule 27; invariant 9). Since D64 step 7
//! the list travels only in the session record `0x04`.

use super::*;
use crate::LinkRecord;

fn v4(a: [u8; 4], port: u16) -> SocketAddr {
    SocketAddr::from((a, port))
}

fn two() -> Candidates {
    Candidates::try_new(vec![v4([203, 0, 113, 5], 0x1234), v4([10, 0, 0, 7], 7)]).expect("valid")
}

fn wire(record: &LinkRecord) -> Vec<u8> {
    let mut out = Vec::new();
    record.encode(&mut out);
    out
}

/// Rule 27: the bytes of a two-address list, and what decode refuses.
#[test]
fn candidates_have_their_wire_form() {
    let record = LinkRecord::Candidates {
        seq: 0x0102_0304_0506_0708,
        list: two(),
    };
    let bytes = wire(&record);
    let mut want = vec![0x04, 1, 2, 3, 4, 5, 6, 7, 8, 2];
    want.extend_from_slice(&[0; 10]);
    want.extend_from_slice(&[0xff, 0xff, 203, 0, 113, 5, 0x12, 0x34]);
    want.extend_from_slice(&[0; 10]);
    want.extend_from_slice(&[0xff, 0xff, 10, 0, 0, 7, 0, 7]);
    assert_eq!(bytes, want);
    assert_eq!(LinkRecord::decode(&bytes), Some(record.clone()));
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[1, 2, 3]);
    assert_eq!(
        LinkRecord::decode(&longer),
        Some(record),
        "trailing bytes ignored"
    );
    let short = &bytes[..bytes.len().saturating_sub(1)];
    assert_eq!(LinkRecord::decode(short), None, "short");
}

/// Rule 27: more than `MAX_CANDIDATES`, or an address no host listens on, refuses the
/// whole list.
#[test]
fn a_long_list_or_a_bad_address_is_refused() {
    let nine = (1..=9).map(|p| v4([10, 0, 0, 1], p)).collect();
    assert_eq!(Candidates::try_new(nine), None, "case=nine");
    let mut bytes = vec![0x04];
    bytes.extend_from_slice(&[0; 8]);
    bytes.push(9);
    bytes.extend_from_slice(&[1; 162]);
    assert_eq!(LinkRecord::decode(&bytes), None, "case=nine on the wire");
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
