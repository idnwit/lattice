//! Golden v1 wire gate: checked-in frames under `tests/fixtures/` decode to
//! the same messages forever and the encoders still write those exact bytes.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test harness mutates small wire vectors and aborts on failure"
)]

mod support;

use lattice_proc_ipc::{decode_reply, decode_request, encode_reply, encode_request};
use lattice_proc_wire::{FrameDecoder, FrameError};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}.bin", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap()
}

fn one_frame(bytes: &[u8]) -> lattice_proc_wire::Frame {
    let mut decoder = FrameDecoder::new();
    decoder.push(bytes);
    let frame = decoder.next_frame().unwrap().unwrap();
    assert_eq!(decoder.next_frame(), Ok(None));
    frame
}

#[test]
fn golden_v1_requests_decode() {
    for (name, want) in support::requests() {
        let got = decode_request(&one_frame(&fixture(name))).unwrap();
        assert_eq!(got, Some(want), "case={name}");
    }
}

#[test]
fn golden_v1_replies_decode() {
    for (name, want) in support::replies() {
        let got = decode_reply(&one_frame(&fixture(name))).unwrap();
        assert_eq!(got, Some(want), "case={name}");
    }
}

#[test]
fn encoder_still_writes_the_golden_bytes() {
    for (name, request) in support::requests() {
        let mut wire = Vec::new();
        encode_request(&request, &mut wire).unwrap();
        assert_eq!(wire, fixture(name), "case={name}");
    }
    for (name, reply) in support::replies() {
        let mut wire = Vec::new();
        encode_reply(&reply, &mut wire).unwrap();
        assert_eq!(wire, fixture(name), "case={name}");
    }
}

#[test]
fn every_fixture_is_covered_by_a_case() {
    let mut files: Vec<String> =
        std::fs::read_dir(format!("{}/tests/fixtures", env!("CARGO_MANIFEST_DIR")))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".bin"))
            .collect();
    files.sort();
    let mut cases: Vec<String> = support::requests()
        .into_iter()
        .map(|(name, _)| format!("{name}.bin"))
        .collect();
    cases.extend(
        support::replies()
            .into_iter()
            .map(|(name, _)| format!("{name}.bin")),
    );
    cases.sort();
    assert_eq!(files, cases);
}

#[test]
fn unknown_tag_is_ignored() {
    let mut wire = fixture("subscribe_request");
    wire.extend_from_slice(&[0x77, 0x77, 0, 0, 0, 2, 0xAB, 0xCD]);
    let len = u32::from_be_bytes(wire[..4].try_into().unwrap()) + 8;
    wire[..4].copy_from_slice(&len.to_be_bytes());
    let want = support::requests()
        .into_iter()
        .find(|(name, _)| *name == "subscribe_request")
        .unwrap()
        .1;
    assert_eq!(decode_request(&one_frame(&wire)).unwrap(), Some(want));
}

#[test]
fn unknown_message_types_decode_to_none() {
    let request_frame = one_frame(&[0, 0, 0, 0, 0xFF, 0xFF, 0, 0]);
    assert_eq!(decode_request(&request_frame), Ok(None));
    let reply_frame = one_frame(&[0, 0, 0, 0, 0x80, 0xFF, 0, 0]);
    assert_eq!(decode_reply(&reply_frame), Ok(None));
}

#[test]
fn nonzero_flags_are_malformed() {
    let mut wire = fixture("hello_request");
    wire[7] = 1;
    let frame = one_frame(&wire);
    assert_eq!(decode_request(&frame), Err(FrameError::BadFlags));
    assert_eq!(decode_reply(&frame), Err(FrameError::BadFlags));
}

#[test]
fn split_frames_decode_identically() {
    let mut wire = fixture("spawn_request");
    wire.extend_from_slice(&fixture("journals_reply"));
    let want_request = support::requests()
        .into_iter()
        .find(|(name, _)| *name == "spawn_request")
        .unwrap()
        .1;
    let want_reply = support::replies()
        .into_iter()
        .find(|(name, _)| *name == "journals_reply")
        .unwrap()
        .1;
    let mut decoder = FrameDecoder::new();
    let mut decoded_request = None;
    let mut decoded_reply = None;
    for byte in &wire {
        decoder.push(std::slice::from_ref(byte));
        while let Some(frame) = decoder.next_frame().unwrap() {
            if decoded_request.is_none() {
                decoded_request = decode_request(&frame).unwrap();
            } else {
                decoded_reply = decode_reply(&frame).unwrap();
            }
        }
    }
    assert_eq!(decoded_request, Some(want_request));
    assert_eq!(decoded_reply, Some(want_reply));
}
