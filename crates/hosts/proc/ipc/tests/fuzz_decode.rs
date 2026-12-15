//! Fuzz-style properties: no panic on any bytes or split, malformed frames
//! fail cleanly, and known frames survive arbitrary chunk boundaries.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test harness helpers: a failure should abort the test"
)]

mod support;

use lattice_proc_ipc::{decode_reply, decode_request};
use lattice_proc_wire::{FrameDecoder, FrameError};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed};

const FIXTURES: &[&str] = &[
    "hello_request",
    "open_request",
    "spawn_request",
    "list_request",
    "subscribe_request",
    "unsubscribe_request",
    "trim_request",
    "input_request",
    "resize_request",
    "signal_request",
    "drop_request",
    "close_request",
    "close_kill_request",
    "wait_request",
    "hello_reply",
    "opened_reply",
    "spawned_reply",
    "journals_reply",
    "entry_out_reply",
    "entry_exit_reply",
    "entry_resize_reply",
    "gap_reply",
    "trimmed_reply",
    "dropped_reply",
    "closed_reply",
    "waited_reply",
    "input_ack_reply",
    "error_reply",
];

fn config() -> Config {
    Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_00a7),
        ..Config::default()
    }
}

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/tests/fixtures/{name}.bin",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn drive(bytes: &[u8], chunk: usize) -> Result<usize, FrameError> {
    let mut decoder = FrameDecoder::new();
    let mut frames = 0;
    for piece in bytes.chunks(chunk.max(1)) {
        decoder.push(piece);
        while let Some(frame) = decoder.next_frame()? {
            let _request = decode_request(&frame);
            let _reply = decode_reply(&frame);
            frames += 1;
        }
    }
    Ok(frames)
}

#[test]
fn fixture_table_matches_support_cases() {
    for (name, _) in support::requests() {
        assert!(FIXTURES.contains(&name), "missing fixture {name}");
    }
    for (name, _) in support::replies() {
        assert!(FIXTURES.contains(&name), "missing fixture {name}");
    }
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn random_bytes_never_panic(
        bytes in proptest::collection::vec(any::<u8>(), 0..512),
        chunk in 1usize..64,
    ) {
        let _outcome = drive(&bytes, chunk);
    }

    #[test]
    fn mutated_golden_frames_never_panic(
        fixture_index in 0usize..FIXTURES.len(),
        flips in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..8),
    ) {
        let mut bytes = fixture(FIXTURES[fixture_index % FIXTURES.len()]);
        let len = bytes.len();
        for (at, value) in flips {
            bytes[at % len] = value;
        }
        let _outcome = drive(&bytes, 7);
    }

    #[test]
    fn frames_survive_any_split(
        first in 0usize..FIXTURES.len(),
        second in 0usize..FIXTURES.len(),
        chunk in 1usize..40,
    ) {
        let mut bytes = fixture(FIXTURES[first % FIXTURES.len()]);
        bytes.extend(fixture(FIXTURES[second % FIXTURES.len()]));
        prop_assert_eq!(drive(&bytes, chunk), Ok(2));
    }

    #[test]
    fn unknown_tags_never_change_decoding(
        name_index in 0usize..FIXTURES.len(),
        extra in proptest::collection::vec(any::<u8>(), 0..16),
    ) {
        let name = FIXTURES[name_index % FIXTURES.len()];
        let original = fixture(name);
        let mut decoder = FrameDecoder::new();
        decoder.push(&original);
        let frame = decoder.next_frame().unwrap().unwrap();
        let before_request = decode_request(&frame).unwrap();
        let before_reply = decode_reply(&frame).unwrap();

        let mut payload = frame.payload().to_vec();
        let extra_len = u32::try_from(extra.len()).unwrap();
        payload.extend_from_slice(&0x7FFEu16.to_be_bytes());
        payload.extend_from_slice(&extra_len.to_be_bytes());
        payload.extend_from_slice(&extra);
        let mut wire = Vec::new();
        let len = u32::try_from(payload.len()).unwrap();
        wire.extend_from_slice(&len.to_be_bytes());
        wire.extend_from_slice(&frame.msg_type().to_be_bytes());
        wire.extend_from_slice(&0u16.to_be_bytes());
        wire.extend_from_slice(&payload);
        let mut decoder = FrameDecoder::new();
        decoder.push(&wire);
        let extended = decoder.next_frame().unwrap().unwrap();
        prop_assert_eq!(decode_request(&extended).unwrap(), before_request);
        prop_assert_eq!(decode_reply(&extended).unwrap(), before_reply);
    }
}
