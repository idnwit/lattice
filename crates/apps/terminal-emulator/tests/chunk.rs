//! Chunk-split invariance over representative terminal scripts.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

mod support;

use std::time::Duration;

use lattice_terminal_emulator::Emulator;
use support::{Obs, observe};

fn session_script() -> Vec<u8> {
    let mut bytes = Vec::new();
    for i in 0..30 {
        bytes.extend(format!("\x1b[3{}mline {i}\x1b[0m\r\n", i % 8).as_bytes());
    }
    bytes.extend(b"\x1b]0;demo;title\x07\x1b[H\x1b[2J\x1b[3J$ ls\r\n");
    bytes.extend("界 e\u{301} wide\r\n".as_bytes());
    bytes.extend(b"\x1b[?1049h\x1b[5;5Hvim\x1b[?6h\x1b[2;4r\x1b[3;2H\x1b[1;31mRED\x1b[0m");
    bytes.extend(b"\x1b[6n\x1b[c\x1b[?2026hsync\x1b[?2026l\x1b[?1049l");
    bytes.extend(b"\x1b[?1h\x1b=\x1b[?2004h\x1b[?1002h\x1b[0m");
    for i in 0..12 {
        bytes.extend(format!("tail {i}\r\n").as_bytes());
    }
    bytes
}

fn replay(chunks: &[&[u8]]) -> Obs {
    let mut emulator = Emulator::new(12, 4).expect("valid emulator size");
    for chunk in chunks {
        emulator
            .feed(chunk, Duration::ZERO)
            .expect("representative script parses");
    }
    observe(&mut emulator)
}

fn whole(script: &[u8]) -> Obs {
    replay(&[script])
}

#[test]
fn chunk_sizes_preserve_observable_state() {
    let script = session_script();
    let expected = whole(&script);
    for size in [1_usize, 2, 3, 7, 64] {
        let chunks: Vec<&[u8]> = script.chunks(size).collect();
        let got = replay(&chunks);
        assert_eq!(got, expected, "case=chunk size {size}");
    }
}

#[test]
fn every_two_way_split_preserves_observable_state() {
    let script = session_script();
    let expected = whole(&script);
    for split in 1..script.len() {
        let left = script.get(..split).expect("split prefix");
        let right = script.get(split..).expect("split suffix");
        let got = replay(&[left, right]);
        assert_eq!(got, expected, "case=split {split}");
    }
}

#[test]
fn split_inside_replies_and_titles_is_invariant() {
    let script = b"\x1b]2;long title\x07ab\x1b[6nc\x1b[cd";
    let expected = whole(script);
    for split in 1..script.len() {
        let left = script.get(..split).expect("prefix");
        let right = script.get(split..).expect("suffix");
        assert_eq!(replay(&[left, right]), expected, "case=split {split}");
    }
}
