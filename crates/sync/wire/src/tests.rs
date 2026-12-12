//! Golden-byte, roundtrip, strictness, and stream-name tests of SP-83..SP-86.

use crate::codec::{decode_message, encode_message};
use crate::error::SyncWireError;
use crate::message::SyncMessage;
use crate::name::{MAX_STREAM_NAME_BYTES, validate_stream_name};

fn hello() -> SyncMessage {
    SyncMessage::Hello {
        stream: "/x".to_owned(),
        incarnation: 1,
        schema_version: 2,
        last_seq: 3,
    }
}

#[test]
fn variant_order_and_field_order_encode_exactly() {
    // Golden bytes of SP-86: variant index first, then fields in declaration
    // order, every integer a minimal varint, strings and bytes length-prefixed.
    let cases: [(SyncMessage, &[u8]); 4] = [
        (hello(), &[0, 2, b'/', b'x', 1, 2, 3]),
        (
            SyncMessage::Snapshot {
                seq: 5,
                incarnation: 7,
                payload: vec![0xaa, 0xbb],
            },
            &[1, 5, 7, 2, 0xaa, 0xbb],
        ),
        (
            SyncMessage::Delta {
                seq: 9,
                ops: vec![1, 2, 3],
            },
            &[2, 9, 3, 1, 2, 3],
        ),
        (SyncMessage::Resync, &[3]),
    ];
    for (message, want) in cases {
        assert_eq!(encode_message(&message), want, "case={message:?}");
        assert_eq!(
            decode_message(want).expect("golden bytes decode"),
            message,
            "case={message:?} decode"
        );
    }
}

#[test]
fn hello_field_order_is_incarnation_then_schema_version_then_last_seq() {
    // Distinct multi-byte varints make a field swap visible in the bytes.
    let message = SyncMessage::Hello {
        stream: "/s".to_owned(),
        incarnation: 300,
        schema_version: 400,
        last_seq: 500,
    };
    let want = [0, 2, b'/', b's', 0xac, 0x02, 0x90, 0x03, 0xf4, 0x03];
    assert_eq!(encode_message(&message), want, "case=field-order");
}

#[test]
fn empty_payloads_and_extreme_integers_roundtrip() {
    let cases = [
        SyncMessage::Hello {
            stream: "/a".to_owned(),
            incarnation: 0,
            schema_version: 0,
            last_seq: 0,
        },
        SyncMessage::Hello {
            stream: "/instances/abc/state".to_owned(),
            incarnation: u64::MAX,
            schema_version: u32::MAX,
            last_seq: u64::MAX,
        },
        SyncMessage::Snapshot {
            seq: 0,
            incarnation: 0,
            payload: vec![],
        },
        SyncMessage::Snapshot {
            seq: u64::MAX,
            incarnation: u64::MAX,
            payload: vec![0; 64],
        },
        SyncMessage::Delta {
            seq: 0,
            ops: vec![],
        },
        SyncMessage::Resync,
    ];
    for message in cases {
        let bytes = encode_message(&message);
        assert_eq!(
            decode_message(&bytes).expect("encoding round-trips"),
            message,
            "case={message:?}"
        );
    }
}

#[test]
fn decode_rejects_unknown_variant() {
    for bytes in [&[4][..], &[0x7f][..]] {
        let error = decode_message(bytes).expect_err("unknown variant");
        assert_eq!(error, SyncWireError::Decode, "case={bytes:?}");
    }
}

#[test]
fn decode_rejects_malformed_and_truncated_bytes() {
    for (name, bytes) in [
        ("empty", &[][..]),
        ("truncated-string", &[0, 2, b'/'][..]),
        ("truncated-variant-varint", &[0x80][..]),
    ] {
        let error = decode_message(bytes).expect_err("malformed");
        assert_eq!(error, SyncWireError::Decode, "case={name}");
    }
}

#[test]
fn decode_rejects_trailing_bytes() {
    for (name, bytes) in [
        ("after-resync", &[3, 0][..]),
        ("after-hello", &[0, 2, b'/', b'x', 1, 2, 3, 0][..]),
    ] {
        let error = decode_message(bytes).expect_err("trailing");
        assert_eq!(error, SyncWireError::Decode, "case={name}");
    }
}

#[test]
fn decode_rejects_noncanonical_nonminimal_varints() {
    // Resync with its variant index in a non-minimal two-byte varint.
    let error = decode_message(&[0x83, 0x00]).expect_err("non-minimal variant");
    assert_eq!(error, SyncWireError::Decode, "case=variant-index");
    // Hello with its stream length in a non-minimal two-byte varint.
    let error =
        decode_message(&[0, 0x82, 0x00, b'/', b'x', 1, 2, 3]).expect_err("non-minimal length");
    assert_eq!(error, SyncWireError::Decode, "case=stream-length");
    // Hello with a non-minimal incarnation varint.
    let error =
        decode_message(&[0, 2, b'/', b'x', 0x81, 0x00, 2, 3]).expect_err("non-minimal integer");
    assert_eq!(error, SyncWireError::Decode, "case=incarnation");
}

#[test]
fn decode_error_carries_stable_code() {
    assert_eq!(
        SyncWireError::Decode.code(),
        "sync_wire.decode",
        "case=code"
    );
}

#[test]
fn stream_names_of_product_streams_are_accepted() {
    for name in [
        "/workspace",
        "/instances/abc/state",
        "/test/state",
        "/a",
        "/0",
        "/a-b_c/0x/z9",
    ] {
        assert!(validate_stream_name(name), "case={name}");
    }
}

#[test]
fn malformed_stream_names_are_rejected() {
    for (name, case) in [
        ("", "empty"),
        ("workspace", "no-leading-slash"),
        ("/", "bare-slash"),
        ("/a/", "trailing-slash"),
        ("//a", "leading-double-slash"),
        ("/a//b", "inner-double-slash"),
        ("/Workspace", "uppercase"),
        ("/aB", "uppercase-letter"),
        ("/a b", "space"),
        ("/a.b", "dot"),
        ("/a+b", "plus"),
        ("/ä", "non-ascii"),
        ("/-a", "segment-starts-with-dash"),
        ("/_a", "segment-starts-with-underscore"),
    ] {
        assert!(!validate_stream_name(name), "case={case}");
    }
}

#[test]
fn stream_name_bound_is_exactly_max_stream_name_bytes() {
    assert_eq!(MAX_STREAM_NAME_BYTES, 256, "case=constant");
    let longest = format!("/{}", "a".repeat(MAX_STREAM_NAME_BYTES - 1));
    assert_eq!(longest.len(), MAX_STREAM_NAME_BYTES, "case=length");
    assert!(validate_stream_name(&longest), "case=at-bound");
    let oversized = format!("/{}", "a".repeat(MAX_STREAM_NAME_BYTES));
    assert!(!validate_stream_name(&oversized), "case=over-bound");
}
