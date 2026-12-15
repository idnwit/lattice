//! Semantic key, paste, and mouse encoding tests.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_terminal_emulator::{Emulator, KeyAction, KeyRequest, Modifiers, MouseRequest};

fn emu(cols: u32, rows: u32) -> Emulator {
    Emulator::new(cols, rows).expect("valid emulator size")
}

fn feed(emulator: &mut Emulator, bytes: &[u8]) {
    emulator
        .feed(bytes, Duration::ZERO)
        .expect("fixed fixture bytes parse");
}

fn key(emulator: &Emulator, name: KeyName) -> Vec<u8> {
    emulator
        .encode_key(&KeyRequest::press(name))
        .expect("valid key request")
}

fn key_with(
    emulator: &Emulator,
    name: KeyName,
    action: KeyAction,
    modifiers: Modifiers,
) -> Vec<u8> {
    emulator
        .encode_key(&KeyRequest::new(name, action, modifiers))
        .expect("valid key request")
}

fn ctrl() -> Modifiers {
    Modifiers::new(false, true, false, false)
}

fn shift() -> Modifiers {
    Modifiers::new(true, false, false, false)
}

fn alt() -> Modifiers {
    Modifiers::new(false, false, true, false)
}

fn meta() -> Modifiers {
    Modifiers::new(false, false, false, true)
}

fn mouse(emulator: &Emulator, request: &MouseRequest) -> Vec<u8> {
    emulator.encode_mouse(request).expect("valid mouse request")
}

#[test]
fn character_keys_follow_xterm_conventions() {
    let e = emu(20, 4);
    assert_eq!(key(&e, KeyName::Character("a".into())), b"a");
    assert_eq!(
        key_with(
            &e,
            KeyName::Character("A".into()),
            KeyAction::Press,
            shift()
        ),
        b"A"
    );
    assert_eq!(
        key_with(&e, KeyName::Character("c".into()), KeyAction::Press, ctrl()),
        vec![0x03]
    );
    assert_eq!(
        key_with(&e, KeyName::Character("C".into()), KeyAction::Press, ctrl()),
        vec![0x03]
    );
    assert_eq!(
        key_with(&e, KeyName::Character("a".into()), KeyAction::Press, alt()),
        b"\x1ba"
    );
    assert_eq!(
        key_with(&e, KeyName::Character("a".into()), KeyAction::Press, meta()),
        b"\x1ba"
    );
    assert_eq!(
        key_with(
            &e,
            KeyName::Character("a".into()),
            KeyAction::Repeat,
            Modifiers::new(false, true, true, false)
        ),
        b"\x1b\x01"
    );
    assert_eq!(
        key_with(
            &e,
            KeyName::Character("é".into()),
            KeyAction::Press,
            Modifiers::default()
        ),
        "é".as_bytes()
    );
}

#[test]
fn named_keys_and_modifiers_follow_xterm_tables() {
    let e = emu(20, 4);
    assert_eq!(key(&e, KeyName::Enter), b"\r");
    assert_eq!(key(&e, KeyName::Escape), b"\x1b");
    assert_eq!(key(&e, KeyName::Tab), b"\t");
    assert_eq!(
        key_with(&e, KeyName::Tab, KeyAction::Press, shift()),
        b"\x1b[Z"
    );
    assert_eq!(key(&e, KeyName::Backspace), b"\x7f");
    assert_eq!(
        key_with(&e, KeyName::Backspace, KeyAction::Press, ctrl()),
        vec![0x08]
    );
    assert_eq!(
        key_with(&e, KeyName::Backspace, KeyAction::Press, alt()),
        vec![0x1b, 0x7f]
    );
    assert_eq!(key(&e, KeyName::Delete), b"\x1b[3~");
    assert_eq!(
        key_with(&e, KeyName::Delete, KeyAction::Press, ctrl()),
        b"\x1b[3;5~"
    );
    assert_eq!(key(&e, KeyName::PageUp), b"\x1b[5~");
    assert_eq!(key(&e, KeyName::PageDown), b"\x1b[6~");
    assert_eq!(key(&e, KeyName::F1), b"\x1bOP");
    assert_eq!(key(&e, KeyName::F4), b"\x1bOS");
    assert_eq!(
        key_with(&e, KeyName::F1, KeyAction::Press, ctrl()),
        b"\x1b[1;5P"
    );
    assert_eq!(key(&e, KeyName::F5), b"\x1b[15~");
    assert_eq!(key(&e, KeyName::F12), b"\x1b[24~");
    assert_eq!(
        key_with(&e, KeyName::F5, KeyAction::Press, ctrl()),
        b"\x1b[15;5~"
    );
}

#[test]
fn arrows_and_home_end_follow_application_cursor_mode() {
    let mut e = emu(20, 4);
    let cases = [
        (KeyName::ArrowUp, b"\x1b[A".as_slice(), b"\x1bOA".as_slice()),
        (KeyName::ArrowDown, b"\x1b[B", b"\x1bOB"),
        (KeyName::ArrowRight, b"\x1b[C", b"\x1bOC"),
        (KeyName::ArrowLeft, b"\x1b[D", b"\x1bOD"),
        (KeyName::Home, b"\x1b[H", b"\x1bOH"),
        (KeyName::End, b"\x1b[F", b"\x1bOF"),
    ];
    for (name, normal, application) in cases {
        assert_eq!(key(&e, name.clone()), normal, "normal {name:?}");
        feed(&mut e, b"\x1b[?1h");
        assert_eq!(key(&e, name.clone()), application, "app {name:?}");
        feed(&mut e, b"\x1b[?1l");
    }
    feed(&mut e, b"\x1b[?1h");
    assert_eq!(
        key_with(&e, KeyName::ArrowUp, KeyAction::Press, ctrl()),
        b"\x1b[1;5A"
    );
    assert_eq!(
        key_with(&e, KeyName::Home, KeyAction::Press, shift()),
        b"\x1b[1;2H"
    );
}

#[test]
fn key_release_is_zero_bytes_and_invalid_character_is_bad_request() {
    let e = emu(10, 2);
    assert!(key_with(&e, KeyName::Enter, KeyAction::Release, ctrl()).is_empty());
    let invalid = KeyRequest::new(
        KeyName::Character("ab".into()),
        KeyAction::Press,
        Modifiers::default(),
    );
    let error = e.encode_key(&invalid).expect_err("two scalars rejected");
    assert_eq!(error.code(), "bad_request");
    let release_invalid = KeyRequest::new(
        KeyName::Character(String::new()),
        KeyAction::Release,
        Modifiers::default(),
    );
    assert_eq!(
        e.encode_key(&release_invalid)
            .expect_err("empty character rejected")
            .code(),
        "bad_request"
    );
}

#[test]
fn backspace_and_keypad_modes_are_tracked() {
    let mut e = emu(20, 2);
    feed(&mut e, b"\x1b=");
    assert!(e.application_keypad());
    assert_eq!(key(&e, KeyName::Enter), b"\r");
    assert_eq!(key(&e, KeyName::F1), b"\x1bOP");
    feed(&mut e, b"\x1b>\x1b[?66h\x1b[?67h");
    assert!(e.application_keypad());
    assert_eq!(key(&e, KeyName::Backspace), vec![0x08]);
    feed(&mut e, b"\x1b[?66l\x1b[?67l");
    assert!(!e.application_keypad());
    assert_eq!(key(&e, KeyName::Backspace), vec![0x7f]);
}

#[test]
fn paste_sanitizes_and_wraps_with_bracketed_paste() {
    let mut e = emu(20, 3);
    let raw = "a\r\nb\rc\td\x00\x1b[201~\x7f\u{0085}e";
    let want = "a\nb\nc\td[201~e";
    assert_eq!(e.encode_paste(raw).expect("valid paste"), want.as_bytes());
    feed(&mut e, b"\x1b[?2004h");
    let mut wrapped = b"\x1b[200~".to_vec();
    wrapped.extend_from_slice(want.as_bytes());
    wrapped.extend_from_slice(b"\x1b[201~");
    assert_eq!(e.encode_paste(raw).expect("valid paste"), wrapped);
    assert!(e.encode_paste("\x00\x1b\x7f").expect("empty").is_empty());
    feed(&mut e, b"\x1b[?2004l");
    let exact = "a".repeat(65_408);
    assert_eq!(e.encode_paste(&exact).expect("at bound").len(), 65_408);
    let over = "a".repeat(65_409);
    assert_eq!(
        e.encode_paste(&over).expect_err("over bound").code(),
        "bad_request"
    );
}

#[test]
fn mouse_legacy_and_sgr_modes_encode_expected_bytes() {
    let mut e = emu(10, 5);
    let press = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        1,
        2,
        Modifiers::default(),
    );
    assert!(mouse(&e, &press).is_empty());
    feed(&mut e, b"\x1b[?1000h");
    assert_eq!(mouse(&e, &press), b"\x1b[M \"#");
    let release = MouseRequest::new(
        MouseAction::Release,
        MouseButton::Left,
        1,
        2,
        Modifiers::default(),
    );
    assert_eq!(mouse(&e, &release), b"\x1b[M#\"#");
    let wheel = MouseRequest::new(
        MouseAction::Wheel,
        MouseButton::WheelUp,
        1,
        2,
        Modifiers::default(),
    );
    assert_eq!(mouse(&e, &wheel), b"\x1b[M`\"#");
    feed(&mut e, b"\x1b[?1006h");
    assert_eq!(mouse(&e, &press), b"\x1b[<0;2;3M");
    assert_eq!(mouse(&e, &release), b"\x1b[<0;2;3m");
    assert_eq!(mouse(&e, &wheel), b"\x1b[<64;2;3M");
    let modified = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        1,
        2,
        Modifiers::new(true, true, false, false),
    );
    assert_eq!(mouse(&e, &modified), b"\x1b[<20;2;3M");
}

#[test]
fn mouse_motion_is_filtered_by_reporting_mode() {
    let mut e = emu(10, 5);
    let motion_left = MouseRequest::new(
        MouseAction::Motion,
        MouseButton::Left,
        1,
        2,
        Modifiers::default(),
    );
    let motion_none = MouseRequest::new(
        MouseAction::Motion,
        MouseButton::None,
        1,
        2,
        Modifiers::default(),
    );
    feed(&mut e, b"\x1b[?1000h\x1b[?1006h");
    assert!(mouse(&e, &motion_left).is_empty());
    feed(&mut e, b"\x1b[?1002h");
    assert_eq!(mouse(&e, &motion_left), b"\x1b[<32;2;3M");
    assert!(mouse(&e, &motion_none).is_empty());
    feed(&mut e, b"\x1b[?1003h");
    assert_eq!(mouse(&e, &motion_none), b"\x1b[<35;2;3M");
    feed(&mut e, b"\x1b[?9h");
    assert!(mouse(&e, &motion_left).is_empty());
    let press = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        1,
        2,
        Modifiers::default(),
    );
    assert_eq!(mouse(&e, &press), b"\x1b[<0;2;3M");
    let release = MouseRequest::new(
        MouseAction::Release,
        MouseButton::Left,
        1,
        2,
        Modifiers::default(),
    );
    assert!(mouse(&e, &release).is_empty());
}

#[test]
fn mouse_validation_coordinates_and_utf8_encoding() {
    let mut e = emu(5, 3);
    let invalid = MouseRequest::new(
        MouseAction::Press,
        MouseButton::None,
        0,
        0,
        Modifiers::default(),
    );
    assert_eq!(
        e.encode_mouse(&invalid).expect_err("invalid pair").code(),
        "bad_request"
    );
    feed(&mut e, b"\x1b[?1000h\x1b[?1006h");
    let outside = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        5,
        0,
        Modifiers::default(),
    );
    assert!(mouse(&e, &outside).is_empty());
    let outside_row = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        0,
        3,
        Modifiers::default(),
    );
    assert!(mouse(&e, &outside_row).is_empty());
    let mut wide = emu(256, 4);
    feed(&mut wide, b"\x1b[?1000h\x1b[?1005h");
    let far = MouseRequest::new(
        MouseAction::Press,
        MouseButton::Left,
        230,
        0,
        Modifiers::default(),
    );
    assert_eq!(mouse(&wide, &far), b"\x1b[M \xc4\x87!");
    feed(&mut wide, b"\x1b[?1005l");
    assert_eq!(
        wide.encode_mouse(&far).expect_err("legacy overflow").code(),
        "bad_request"
    );
}

#[test]
fn request_accessors_expose_constructed_inputs() {
    let modifiers = Modifiers::new(true, true, true, true);
    assert!(modifiers.shift());
    assert!(modifiers.ctrl());
    assert!(modifiers.alt());
    assert!(modifiers.meta());
    let key = KeyRequest::new(KeyName::F1, KeyAction::Release, modifiers);
    assert_eq!(key.name(), &KeyName::F1);
    assert_eq!(key.action(), KeyAction::Release);
    assert_eq!(key.modifiers(), modifiers);
    let mouse = MouseRequest::new(MouseAction::Press, MouseButton::Left, 3, 2, modifiers);
    assert_eq!(mouse.action(), MouseAction::Press);
    assert_eq!(mouse.button(), MouseButton::Left);
    assert_eq!(mouse.col(), 3);
    assert_eq!(mouse.row(), 2);
    assert_eq!(mouse.modifiers(), modifiers);
}
