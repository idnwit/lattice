//! Query replies of the terminal emulation spec (TE-1 to TE-6, TE-25).

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::{Emulator, MAX_REPLY_BYTES};

/// Largest output chunk of one process event (PR-51).
const OUTPUT_CHUNK: usize = 16_384;

fn emu() -> Emulator {
    Emulator::new(80, 24).expect("valid emulator size")
}

fn ask(emulator: &mut Emulator, bytes: &[u8]) -> String {
    emulator
        .feed(bytes, Duration::ZERO)
        .expect("fixed fixture bytes parse");
    String::from_utf8(emulator.take_replies()).expect("replies are ASCII")
}

#[test]
fn replies_follow_query_order() {
    let mut e = emu();
    let replies = ask(&mut e, b"\x1b[6n\x1b[?u\x1b[c\x1b[5n\x1b[>q");
    assert_eq!(
        replies,
        "\x1b[1;1R\x1b[?0u\x1b[?6c\x1b[0n\x1bP>|lattice\x1b\\"
    );
}

#[test]
fn private_mode_requests_report_set_and_reset() {
    for mode in [
        1, 6, 7, 9, 12, 25, 47, 67, 1000, 1002, 1003, 1005, 1006, 1047, 1048, 1049, 2004, 2026,
    ] {
        let mut e = emu();
        ask(&mut e, format!("\x1b[?{mode}h").as_bytes());
        let set = ask(&mut e, format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(set, format!("\x1b[?{mode};1$y"), "case=set mode={mode}");
        ask(&mut e, format!("\x1b[?{mode}l").as_bytes());
        let reset = ask(&mut e, format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(reset, format!("\x1b[?{mode};2$y"), "case=reset mode={mode}");
    }
}

#[test]
fn unimplemented_modes_report_zero() {
    let mut e = emu();
    for mode in [0, 2, 66, 1004, 1007, 1016, 2027, 2031, 9999] {
        ask(&mut e, format!("\x1b[?{mode}h").as_bytes());
        let got = ask(&mut e, format!("\x1b[?{mode}$p").as_bytes());
        assert_eq!(got, format!("\x1b[?{mode};0$y"), "case={mode}");
    }
    assert_eq!(ask(&mut e, b"\x1b[4$p"), "\x1b[4;0$y");
    assert_eq!(ask(&mut e, b"\x1b[20$p"), "\x1b[20;0$y");
}

#[test]
fn identity_and_size_queries_reply() {
    let mut e = emu();
    for query in [&b"\x1b[>q"[..], b"\x1b[>0q"] {
        assert_eq!(ask(&mut e, query), "\x1bP>|lattice\x1b\\");
    }
    for query in [&b"\x1b[>c"[..], b"\x1b[>0c"] {
        assert_eq!(ask(&mut e, query), "\x1b[>0;0;0c");
    }
    assert_eq!(ask(&mut e, b"\x1b[18t"), "\x1b[8;24;80t");
    e.resize(100, 30).expect("resize");
    assert_eq!(ask(&mut e, b"\x1b[18t"), "\x1b[8;30;100t");
    assert_eq!(ask(&mut e, b"\x1b[>1q\x1b[>1c\x1b[14t\x1b[t"), "");
}

fn token_rgb(name: &str) -> String {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/design-system/tokens.json"
    ))
    .expect("tokens.json");
    let json: serde_json::Value = serde_json::from_str(&raw).expect("tokens parse");
    let hex = json["color"][name]["value"].as_str().expect("color value");
    let pair = |at: usize| hex.get(at..at + 2).expect("hex pair").to_lowercase();
    let (r, g, b) = (pair(1), pair(3), pair(5));
    format!("rgb:{r}{r}/{g}{g}/{b}{b}")
}

#[test]
fn color_queries_report_design_tokens_with_the_query_terminator() {
    let mut e = emu();
    for (number, token) in [(10, "fg/term"), (11, "bg/0"), (12, "accent")] {
        let rgb = token_rgb(token);
        for terminator in ["\x07", "\x1b\\"] {
            let query = format!("\x1b]{number};?{terminator}");
            assert_eq!(
                ask(&mut e, query.as_bytes()),
                format!("\x1b]{number};{rgb}{terminator}"),
                "case={number}"
            );
        }
    }
}

#[test]
fn color_set_requests_are_ignored() {
    let mut e = emu();
    let query = b"\x1b]10;?\x07\x1b]11;?\x07\x1b]12;?\x07";
    let want = format!(
        "\x1b]10;{}\x07\x1b]11;{}\x07\x1b]12;{}\x07",
        token_rgb("fg/term"),
        token_rgb("bg/0"),
        token_rgb("accent")
    );
    assert_eq!(ask(&mut e, query), want, "case=before");
    let set = b"\x1b]10;#ff0000\x07\x1b]11;rgb:ff/00/00\x1b\\\x1b]12;red\x07";
    assert_eq!(ask(&mut e, set), "");
    assert_eq!(ask(&mut e, query), want, "case=after");
}

#[test]
fn a_flood_of_queries_keeps_whole_replies_within_the_bound() {
    let queries: [(&[u8], &str); 9] = [
        (b"\x1b[c", "\x1b[?6c"),
        (b"\x1b[6n", "\x1b[96;256R"),
        (b"\x1b[>q", "\x1bP>|lattice\x1b\\"),
        (b"\x1b[>c", "\x1b[>0;0;0c"),
        (b"\x1b[18t", "\x1b[8;96;256t"),
        (b"\x1b]10;?", "\x1b]10;rgb:c9c9/cece/d2d2\x1b\\"),
        (b"\x1b[?u", "\x1b[?0u"),
        (b"\x1b[$p", "\x1b[0;0$y"),
        (b"\x1b[?$p", "\x1b[?0;0$y"),
    ];
    for (query, reply) in queries {
        let mut e = Emulator::new(256, 96).expect("largest grid");
        e.feed(b"\x1b[96;256H", Duration::ZERO).expect("move");
        let flood: Vec<u8> = query.iter().copied().cycle().take(OUTPUT_CHUNK).collect();
        let replies = ask(&mut e, &flood);
        assert!(replies.len() <= MAX_REPLY_BYTES, "case={reply:?}");
        let count = replies.len() / reply.len();
        assert_eq!(replies, reply.repeat(count), "case={reply:?}");
        let asked = OUTPUT_CHUNK / query.len() - 1;
        assert!(
            count >= asked.min(MAX_REPLY_BYTES / reply.len()),
            "case={reply:?} count={count}"
        );
        assert_eq!(ask(&mut e, b"\x18\x1b[c"), "\x1b[?6c", "case=drained");
    }
}
