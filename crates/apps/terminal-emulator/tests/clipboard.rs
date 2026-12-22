//! OSC 52 clipboard writes (TV-33, TV-34).

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::{Emulator, MAX_CLIPBOARD_TEXT_BYTES};

fn emu() -> Emulator {
    Emulator::new(20, 3).expect("valid size")
}

fn feed(emulator: &mut Emulator, bytes: &[u8]) {
    emulator.feed(bytes, Duration::ZERO).expect("bytes parse");
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut word = [0_u8; 3];
        word[..chunk.len()].copy_from_slice(chunk);
        let value = u32::from_be_bytes([0, word[0], word[1], word[2]]);
        for index in 0..4 {
            if index <= chunk.len() {
                let six = (value >> (18 - 6 * index)) & 63;
                out.push(char::from(TABLE[six as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn osc52(targets: &str, data: &str) -> Vec<u8> {
    format!("\x1b]52;{targets};{data}\x07").into_bytes()
}

#[test]
fn a_write_to_c_or_no_target_is_stored_and_counted() {
    let mut emulator = emu();
    feed(&mut emulator, &osc52("c", &base64(b"hello")));
    assert_eq!(emulator.clipboard_seq(), 1);
    assert_eq!(emulator.clipboard_text(1), Some("hello"));
    feed(&mut emulator, b"\x1b]52;;aMOp\x1b\\");
    assert_eq!(emulator.clipboard_seq(), 2);
    assert_eq!(emulator.clipboard_text(2), Some("h\u{e9}"));
    assert_eq!(emulator.clipboard_text(1), None, "case=stale-seq");
    assert!(emulator.take_replies().is_empty());
}

#[test]
fn invalid_writes_are_ignored_without_a_reply() {
    let cases = [
        ("read", osc52("c", "?")),
        ("primary", osc52("p", "aGk=")),
        ("bad-alphabet", osc52("c", "a*k=")),
        ("bad-length", osc52("c", "aGk")),
        ("bad-padding", osc52("c", "a===")),
        ("inner-padding", osc52("c", "aG==aGk=")),
        ("bad-utf8", osc52("c", &base64(&[0xff, 0xfe]))),
        ("empty", osc52("c", "")),
        ("extra-field", b"\x1b]52;c;aGk=;x\x07".to_vec()),
    ];
    for (case, bytes) in cases {
        let mut emulator = emu();
        feed(&mut emulator, &bytes);
        assert_eq!(emulator.clipboard_seq(), 0, "case={case}");
        assert!(emulator.take_replies().is_empty(), "case={case}");
    }
}

#[test]
fn the_size_bound_is_exact_and_truncation_never_stores() {
    let max = MAX_CLIPBOARD_TEXT_BYTES;
    for (case, len, accepted) in [
        ("max", max, true),
        ("over", max + 1, false),
        ("huge", max * 3, false),
    ] {
        let mut emulator = emu();
        feed(&mut emulator, &osc52("c", &base64(&vec![b'a'; len])));
        assert_eq!(emulator.clipboard_seq(), u64::from(accepted), "case={case}");
        assert_eq!(
            emulator.clipboard_text(1).map(str::len),
            accepted.then_some(len),
            "case={case}"
        );
    }
}

#[test]
fn the_sequence_is_the_same_however_the_journal_is_chunked() {
    let mut stream = Vec::new();
    for word in ["one", "two", "three"] {
        stream.extend(osc52("c", &base64(word.as_bytes())));
        stream.extend_from_slice(b"text\r\n\x1bc");
    }
    let mut whole = emu();
    feed(&mut whole, &stream);
    let mut bytewise = emu();
    for byte in &stream {
        feed(&mut bytewise, std::slice::from_ref(byte));
    }
    assert_eq!(whole.clipboard_seq(), 3);
    assert_eq!(bytewise.clipboard_seq(), 3);
    assert_eq!(bytewise.clipboard_text(3), Some("three"));
}

#[test]
fn the_bound_matches_the_effect_payload_bound() {
    let source = include_str!("../../../app-sdk/wasm-runtime/src/bounds.rs");
    assert!(source.contains("pub const MAX_EFFECT_PAYLOAD_BYTES: usize = 65_536;"));
    // A postcard string carries a 3-byte length at this size.
    assert_eq!(MAX_CLIPBOARD_TEXT_BYTES, 65_536 - 3);
}
