//! Session record layouts and malformed input (16-link-handshake.md, rule 12 and the inner
//! kinds table; 13-path-control.md, rule 27).

use super::*;
use std::net::SocketAddr;

fn wire(record: &LinkRecord) -> Vec<u8> {
    let mut out = Vec::new();
    record.encode(&mut out);
    out
}

fn addr(s: &str) -> SocketAddr {
    s.parse().unwrap()
}

#[test]
fn every_record_has_its_spec_layout() {
    let list = Candidates::try_new(vec![addr("192.0.2.1:4433")]).unwrap();
    let v4 = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 192, 0, 2, 1, 0x11, 0x51,
    ];
    let cases = [
        ("CONFIRM", LinkRecord::Confirm, vec![0x01]),
        (
            "PING",
            LinkRecord::Ping(0x0102_0304_0506_0708),
            vec![0x02, 1, 2, 3, 4, 5, 6, 7, 8],
        ),
        (
            "PONG",
            LinkRecord::Pong(9),
            vec![0x03, 0, 0, 0, 0, 0, 0, 0, 9],
        ),
        (
            "CANDIDATES",
            LinkRecord::Candidates { seq: 2, list },
            [&[0x04, 0, 0, 0, 0, 0, 0, 0, 2, 1][..], &v4[..]].concat(),
        ),
        (
            "CANDIDATES_ACK",
            LinkRecord::CandidatesAck(3),
            vec![0x05, 0, 0, 0, 0, 0, 0, 0, 3],
        ),
    ];
    for (name, record, want) in cases {
        let got = wire(&record);
        assert_eq!(got, want, "case={name}");
        assert_eq!(LinkRecord::decode(&got), Some(record), "case={name}");
    }
}

/// 13-path-control.md, rule 27: a `CANDIDATES` record is at most 154 bytes.
#[test]
fn a_full_candidates_record_is_154_bytes() {
    let addrs = (1..=8)
        .map(|i| addr(&format!("[2001:db8::{i}]:{i}")))
        .collect();
    let list = Candidates::try_new(addrs).unwrap();
    let record = LinkRecord::Candidates {
        seq: u64::MAX,
        list,
    };
    let bytes = wire(&record);
    assert_eq!(bytes.len(), 154);
    assert_eq!(LinkRecord::decode(&bytes), Some(record));
}

#[test]
fn a_bad_record_is_refused() {
    let nine = [&[0x04, 0, 0, 0, 0, 0, 0, 0, 1, 9][..], &[1; 18 * 9][..]].concat();
    let mut port_zero = vec![0x04, 0, 0, 0, 0, 0, 0, 0, 1, 1];
    port_zero.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 192, 0, 2, 1, 0, 0]);
    let short_list = vec![0x04, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0];
    let cases: [(&str, Vec<u8>); 9] = [
        ("empty", vec![]),
        ("kind 0x00", vec![0x00, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("kind 0x06", vec![0x06, 0, 0, 0, 0, 0, 0, 0, 0]),
        ("short PING", vec![0x02, 0, 0, 0, 0, 0, 0, 0]),
        ("short ACK", vec![0x05]),
        ("CANDIDATES without n", vec![0x04, 0, 0, 0, 0, 0, 0, 0, 1]),
        ("CANDIDATES n = 9", nine),
        ("CANDIDATES port 0", port_zero),
        ("CANDIDATES short list", short_list),
    ];
    for (name, bytes) in cases {
        assert_eq!(LinkRecord::decode(&bytes), None, "case={name}");
    }
}

#[test]
fn bytes_after_a_record_are_ignored() {
    let cases = [
        LinkRecord::Confirm,
        LinkRecord::Ping(1),
        LinkRecord::CandidatesAck(2),
        LinkRecord::Candidates {
            seq: 3,
            list: Candidates::try_new(vec![]).unwrap(),
        },
    ];
    for record in cases {
        let mut bytes = wire(&record);
        bytes.extend_from_slice(&[0xff; 5]);
        assert_eq!(
            LinkRecord::decode(&bytes),
            Some(record.clone()),
            "case={record:?}"
        );
    }
}
