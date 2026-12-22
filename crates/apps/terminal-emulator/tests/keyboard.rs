//! Kitty keyboard protocol flags and key encoding (TE-8 to TE-27).

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_terminal_emulator::{
    Emulator, KeyAction, KeyRequest, MAX_KEYBOARD_STACK, Modifiers, MouseRequest,
};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn emu() -> Emulator {
    Emulator::new(20, 4).expect("valid emulator size")
}

fn ask(emulator: &mut Emulator, bytes: &[u8]) -> String {
    emulator
        .feed(bytes, Duration::ZERO)
        .expect("fixed fixture bytes parse");
    String::from_utf8(emulator.take_replies()).expect("replies are ASCII")
}

fn flags(emulator: &mut Emulator) -> String {
    ask(emulator, b"\x1b[?u")
}

fn reply(value: u8) -> String {
    format!("\x1b[?{value}u")
}

fn encode(emulator: &Emulator, name: KeyName, held: &str) -> Vec<u8> {
    let modifiers = Modifiers::new(
        held.contains('s'),
        held.contains('c'),
        held.contains('a'),
        held.contains('m'),
    );
    emulator
        .encode_key(&KeyRequest::new(name, KeyAction::Press, modifiers))
        .expect("valid key request")
}

fn ch(text: &str) -> KeyName {
    KeyName::Character(text.to_owned())
}

/// Checks `(name, modifiers, bytes)` rows against one emulator.
fn check(emulator: &Emulator, rows: &[(KeyName, &str, &str)]) {
    for (name, held, want) in rows {
        let got = encode(emulator, name.clone(), held);
        assert_eq!(
            String::from_utf8_lossy(&got),
            *want,
            "case={name:?} mods={held}"
        );
    }
}

#[test]
fn only_supported_flags_are_stored() {
    for (push, want) in [
        (1, 1),
        (2, 0),
        (4, 0),
        (5, 1),
        (8, 0),
        (9, 1),
        (16, 0),
        (31, 1),
    ] {
        let mut e = emu();
        ask(&mut e, format!("\x1b[>{push}u").as_bytes());
        assert_eq!(flags(&mut e), reply(want), "case={push}");
    }
}

#[test]
fn set_replaces_adds_and_removes() {
    let mut e = emu();
    ask(&mut e, b"\x1b[=1u");
    assert_eq!(flags(&mut e), reply(1));
    ask(&mut e, b"\x1b[=8;2u");
    assert_eq!(flags(&mut e), reply(1), "case=add unsupported");
    ask(&mut e, b"\x1b[=1;3u");
    assert_eq!(flags(&mut e), reply(0));
    ask(&mut e, b"\x1b[=1;2u");
    assert_eq!(flags(&mut e), reply(1));
    ask(&mut e, b"\x1b[=0;4u");
    assert_eq!(flags(&mut e), reply(1), "case=unknown mode");
    ask(&mut e, b"\x1b[=u");
    assert_eq!(flags(&mut e), reply(0));
}

#[test]
fn push_saves_and_pop_restores() {
    let mut e = emu();
    ask(&mut e, b"\x1b[=1u\x1b[>u");
    assert_eq!(flags(&mut e), reply(0), "case=absent flags");
    ask(&mut e, b"\x1b[>1u");
    assert_eq!(flags(&mut e), reply(1));
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0));
    ask(&mut e, b"\x1b[<0u");
    assert_eq!(flags(&mut e), reply(1), "case=zero pops one");
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=past the first entry");
    ask(&mut e, b"\x1b[=1u\x1b[>0u\x1b[>0u\x1b[<2u");
    assert_eq!(flags(&mut e), reply(1), "case=count");
    ask(&mut e, b"\x1b[>1u\x1b[<65535u");
    assert_eq!(flags(&mut e), reply(0), "case=huge count");
}

#[test]
fn a_full_stack_drops_its_oldest_entry() {
    let mut e = emu();
    // Saves 1, then 0, then `MAX_KEYBOARD_STACK - 1` times 1.
    ask(&mut e, b"\x1b[=1u\x1b[>0u\x1b[>1u");
    for _ in 0..MAX_KEYBOARD_STACK - 1 {
        ask(&mut e, b"\x1b[>1u");
    }
    ask(
        &mut e,
        format!("\x1b[<{}u", MAX_KEYBOARD_STACK - 1).as_bytes(),
    );
    assert_eq!(flags(&mut e), reply(1));
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=oldest surviving entry");
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=dropped entry");
}

#[test]
fn screens_keep_separate_flags_and_stacks() {
    let mut e = emu();
    ask(&mut e, b"\x1b[>1u\x1b[?47h");
    assert_eq!(flags(&mut e), reply(0));
    ask(&mut e, b"\x1b[>1u\x1b[?47l");
    assert_eq!(flags(&mut e), reply(1));
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0));
    ask(&mut e, b"\x1b[?47h");
    assert_eq!(flags(&mut e), reply(1));
}

#[test]
fn entering_the_alternate_screen_clears_its_flags_and_stack() {
    let mut e = emu();
    ask(&mut e, b"\x1b[=1u\x1b[>1u\x1b[?1049h\x1b[=1u\x1b[>1u");
    // A crashed editor that restored the screen but not the keyboard.
    ask(&mut e, b"\x1b[?1049l\x1b[?1049h");
    assert_eq!(flags(&mut e), reply(0), "case=flags");
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=stack");
    ask(&mut e, b"\x1b[=1u\x1b[?1049h");
    assert_eq!(flags(&mut e), reply(0), "case=already alternate");
    ask(&mut e, b"\x1b[?1049l");
    assert_eq!(flags(&mut e), reply(1), "case=main flags");
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(1), "case=main stack");
}

#[test]
fn full_reset_clears_both_screens() {
    let mut e = emu();
    ask(&mut e, b"\x1b[=1u\x1b[>1u\x1b[?47h\x1b[=1u\x1b[>1u\x1bc");
    assert_eq!(flags(&mut e), reply(0));
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=main stack");
    ask(&mut e, b"\x1b[?47h");
    assert_eq!(flags(&mut e), reply(0), "case=alt flags");
    ask(&mut e, b"\x1b[<u");
    assert_eq!(flags(&mut e), reply(0), "case=alt stack");
}

#[test]
fn flags_zero_keeps_legacy_encoding() {
    let mut e = emu();
    ask(&mut e, b"\x1b[>1u\x1b[<u");
    check(
        &e,
        &[
            (KeyName::Enter, "s", "\r"),
            (KeyName::Escape, "", "\x1b"),
            (ch("c"), "c", "\x03"),
            (ch("a"), "a", "\x1ba"),
            (KeyName::Tab, "s", "\x1b[Z"),
        ],
    );
}

#[test]
fn disambiguate_flag_encodes_ambiguous_keys() {
    let mut e = emu();
    ask(&mut e, b"\x1b[>1u");
    check(
        &e,
        &[
            (KeyName::Escape, "", "\x1b[27u"),
            (KeyName::Escape, "s", "\x1b[27;2u"),
            (ch("c"), "c", "\x1b[99;5u"),
            (ch("C"), "sc", "\x1b[99;6u"),
            (ch("a"), "a", "\x1b[97;3u"),
            (ch("a"), "m", "\x1b[97;9u"),
            (ch("A"), "sa", "\x1b[97;4u"),
            (ch("É"), "a", "\x1b[233;3u"),
            (ch("["), "a", "\x1b[91;3u"),
            (ch(" "), "c", "\x1b[32;5u"),
            (ch("a"), "scam", "\x1b[97;16u"),
            (ch("@"), "c", "\x1b[64;5u"),
            (ch("a"), "", "a"),
            (ch("A"), "s", "A"),
            (ch("é"), "", "é"),
            (KeyName::Enter, "", "\r"),
            (KeyName::Tab, "", "\t"),
            (KeyName::Backspace, "", "\x7f"),
            (KeyName::Enter, "s", "\x1b[13;2u"),
            (KeyName::Enter, "c", "\x1b[13;5u"),
            (KeyName::Tab, "s", "\x1b[9;2u"),
            (KeyName::Backspace, "c", "\x1b[127;5u"),
            (KeyName::Backspace, "a", "\x1b[127;3u"),
        ],
    );
}

#[test]
fn the_report_all_keys_flag_is_ignored() {
    let mut e = emu();
    ask(&mut e, b"\x1b[>8u");
    check(
        &e,
        &[
            (ch("a"), "", "a"),
            (ch("A"), "s", "A"),
            (KeyName::Enter, "s", "\r"),
            (KeyName::Escape, "", "\x1b"),
        ],
    );
    ask(&mut e, b"\x1b[>9u");
    check(
        &e,
        &[
            (ch("a"), "", "a"),
            (ch("A"), "s", "A"),
            (KeyName::Enter, "", "\r"),
            (KeyName::Enter, "s", "\x1b[13;2u"),
        ],
    );
}

#[test]
fn cursor_editing_and_function_keys_keep_legacy_forms() {
    for push in [&b""[..], b"\x1b[>1u"] {
        let mut e = emu();
        ask(&mut e, push);
        check(
            &e,
            &[
                (KeyName::ArrowUp, "", "\x1b[A"),
                (KeyName::ArrowUp, "s", "\x1b[1;2A"),
                (KeyName::Home, "", "\x1b[H"),
                (KeyName::Delete, "", "\x1b[3~"),
                (KeyName::PageUp, "c", "\x1b[5;5~"),
                (KeyName::F1, "", "\x1bOP"),
                (KeyName::F1, "c", "\x1b[1;5P"),
                (KeyName::F2, "", "\x1bOQ"),
                (KeyName::F3, "", "\x1bOR"),
                (KeyName::F4, "", "\x1bOS"),
                (KeyName::F5, "", "\x1b[15~"),
            ],
        );
        ask(&mut e, b"\x1b[?1h");
        check(
            &e,
            &[
                (KeyName::ArrowUp, "", "\x1bOA"),
                (KeyName::ArrowUp, "c", "\x1b[1;5A"),
            ],
        );
    }
}

#[test]
fn modified_f3_avoids_the_cursor_report_form_under_flag_one() {
    let mut e = emu();
    check(&e, &[(KeyName::F3, "c", "\x1b[1;5R")]);
    ask(&mut e, b"\x1b[>1u");
    check(
        &e,
        &[
            (KeyName::F3, "s", "\x1b[13;2~"),
            (KeyName::F3, "a", "\x1b[13;3~"),
            (KeyName::F3, "c", "\x1b[13;5~"),
            (KeyName::F3, "m", "\x1b[13;9~"),
        ],
    );
}

#[test]
fn release_encodes_nothing_under_flags() {
    let mut e = emu();
    ask(&mut e, b"\x1b[>9u");
    let release = KeyRequest::new(KeyName::Enter, KeyAction::Release, Modifiers::default());
    assert!(e.encode_key(&release).expect("valid").is_empty());
}

#[test]
fn paste_and_mouse_do_not_depend_on_flags() {
    let click = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        1,
        1,
        Modifiers::new(true, false, false, false),
    );
    let observe = |push: &[u8]| {
        let mut e = emu();
        ask(&mut e, b"\x1b[?1000h\x1b[?1006h\x1b[?2004h");
        ask(&mut e, push);
        let paste = e.encode_paste("a\r\nb").expect("paste");
        (paste, e.encode_mouse(&click).expect("mouse"))
    };
    assert_eq!(observe(b""), observe(b"\x1b[>1u"));
}

/// The bytes Claude Code writes when it starts, then after the keyboard reply.
#[test]
fn claude_code_start_up_enables_shift_enter() {
    let mut e = emu();
    let replies = ask(&mut e, b"\x1b[>0q\x1b[?u\x1b[c");
    assert_eq!(replies, "\x1bP>|lattice\x1b\\\x1b[?0u\x1b[?6c");
    let replies = ask(&mut e, b"\x1b[<u\x1b[>5u\x1b[>4;2m\x1b[?2026$p");
    assert_eq!(replies, "\x1b[?2026;2$y");
    assert_eq!(encode(&e, KeyName::Enter, "s"), b"\x1b[13;2u");
    assert_eq!(encode(&e, KeyName::Enter, ""), b"\r");
    let snapshot = e.snapshot().expect("snapshot");
    assert_eq!(snapshot.cursor().col(), 0, "case=nothing printed");
}

/// The bytes Codex writes when it starts.
#[test]
fn codex_start_up_enables_shift_enter() {
    let mut e = emu();
    let replies = ask(
        &mut e,
        b"\x1b[?u\x1b[?1007$p\x1b[c\x1b[6n\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[>7u",
    );
    assert_eq!(
        replies,
        "\x1b[?0u\x1b[?1007;0$y\x1b[?6c\x1b[1;1R\
         \x1b]10;rgb:c9c9/cece/d2d2\x1b\\\x1b]11;rgb:0a0a/0c0c/0d0d\x1b\\"
    );
    assert_eq!(flags(&mut e), reply(1));
    assert_eq!(encode(&e, KeyName::Enter, "s"), b"\x1b[13;2u");
}

fn keyboard_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => any::<u16>().prop_map(|n| format!("\x1b[>{n}u").into_bytes()),
        1 => any::<u16>().prop_map(|n| format!("\x1b[<{n}u").into_bytes()),
        1 => (any::<u16>(), 0_u8..5).prop_map(|(n, m)| format!("\x1b[={n};{m}u").into_bytes()),
        1 => Just(b"\x1b[?1049h".to_vec()),
        1 => Just(b"\x1b[?1049l".to_vec()),
        1 => Just(b"\x1b[?47h".to_vec()),
        1 => Just(b"\x1b[?47l".to_vec()),
        1 => prop::collection::vec(any::<u8>(), 0..16),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        rng_seed: RngSeed::Fixed(0x5eed_0000_0000_00ea),
        ..ProptestConfig::default()
    })]

    #[test]
    fn keyboard_stacks_stay_bounded(chunks in prop::collection::vec(keyboard_bytes(), 0..96)) {
        let mut e = emu();
        for chunk in chunks {
            e.feed(&chunk, Duration::ZERO).expect("feed");
            let _replies = e.take_replies();
        }
        // Leave any partial sequence, then drain each screen's whole stack.
        ask(&mut e, b"\x18\x1b\\");
        for screen in [&b"\x1b[?47l"[..], b"\x1b[?47h"] {
            ask(&mut e, screen);
            let active = flags(&mut e);
            prop_assert!([0, 1].map(reply).contains(&active), "flags={active:?}");
            ask(&mut e, format!("\x1b[<{MAX_KEYBOARD_STACK}u\x1b[<u").as_bytes());
            prop_assert_eq!(flags(&mut e), reply(0));
        }
    }
}

#[test]
fn control_digits_and_slash_send_legacy_control_bytes() {
    let mut e = emu();
    check(
        &e,
        &[
            (ch("2"), "c", "\x00"),
            (ch("3"), "c", "\x1b"),
            (ch("4"), "c", "\x1c"),
            (ch("5"), "c", "\x1d"),
            (ch("6"), "c", "\x1e"),
            (ch("7"), "c", "\x1f"),
            (ch("8"), "c", "\x7f"),
            (ch("/"), "c", "\x1f"),
            (ch("0"), "c", "0"),
            (ch("1"), "c", "1"),
            (ch("9"), "c", "9"),
            (ch("2"), "sc", "\x00"),
            (ch("6"), "ca", "\x1b\x1e"),
            (ch("2"), "", "2"),
        ],
    );
    ask(&mut e, b"\x1b[>1u");
    check(
        &e,
        &[
            (ch("2"), "c", "\x1b[50;5u"),
            (ch("6"), "sc", "\x1b[54;6u"),
            (ch("/"), "c", "\x1b[47;5u"),
            (ch("1"), "c", "\x1b[49;5u"),
        ],
    );
}
