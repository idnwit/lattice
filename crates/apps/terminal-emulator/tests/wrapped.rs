//! Wrapped flags and alternate-screen exposure (TV-23 input).

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::Emulator;

fn emu(cols: u32, rows: u32, bytes: &str) -> Emulator {
    let mut emulator = Emulator::new(cols, rows).expect("valid size");
    feed(&mut emulator, bytes);
    emulator
}

fn feed(emulator: &mut Emulator, bytes: &str) {
    emulator
        .feed(bytes.as_bytes(), Duration::ZERO)
        .expect("bytes parse");
}

fn flags(emulator: &Emulator) -> String {
    emulator
        .wrapped_rows()
        .into_iter()
        .map(|wrapped| if wrapped { '1' } else { '0' })
        .collect()
}

fn history(emulator: &Emulator) -> Vec<bool> {
    let meta = emulator.scrollback_meta();
    emulator
        .scrollback_before(meta.epoch(), meta.next_seq(), 64)
        .expect("page")
        .rows()
        .iter()
        .map(|row| row.wrapped())
        .collect()
}

#[test]
fn only_auto_wrap_marks_a_row() {
    let cases = [
        ("fits", "abcd", "000"),
        ("wraps", "abcde", "100"),
        ("wraps-twice", "abcdefghi", "110"),
        ("line-feed", "abcd\r\ne", "000"),
        ("wide-early", "abc\u{6f22}", "100"),
        ("auto-wrap-off", "\x1b[?7labcdef", "000"),
    ];
    for (case, input, want) in cases {
        assert_eq!(flags(&emu(4, 3, input)), want, "case={case}");
    }
}

#[test]
fn flag_scrolls_into_history_with_its_row() {
    let emulator = emu(4, 2, "abcdefgh\r\nx\r\ny");
    assert_eq!(history(&emulator), vec![true, false]);
    assert_eq!(flags(&emulator), "00");
}

#[test]
fn erasing_or_overwriting_the_row_end_clears_the_flag() {
    let cases = [
        ("erase-right", "abcde\x1b[1;2H\x1b[K", "000"),
        ("erase-left", "abcde\x1b[1;2H\x1b[1K", "100"),
        ("erase-line", "abcde\x1b[1;1H\x1b[2K", "000"),
        ("erase-screen", "abcde\x1b[2J", "000"),
        ("erase-chars", "abcde\x1b[1;3H\x1b[9X", "000"),
        ("delete-chars", "abcde\x1b[1;1H\x1b[P", "000"),
        ("insert-chars", "abcde\x1b[1;1H\x1b[@", "000"),
        ("overwrite-end", "abcde\x1b[1;4Hz", "000"),
        ("overwrite-start", "abcde\x1b[1;1Hz", "100"),
        ("insert-line-between", "abcde\x1b[2;1H\x1b[L", "000"),
        ("delete-line-below", "abcde\x1b[2;1H\x1b[M", "000"),
    ];
    for (case, input, want) in cases {
        assert_eq!(flags(&emu(4, 3, input)), want, "case={case}");
    }
}

#[test]
fn resize_keeps_flags_on_screen_and_in_history() {
    let mut emulator = emu(4, 3, "abcdefgh\r\nx");
    emulator.resize(6, 3).expect("wider");
    assert_eq!(flags(&emulator), "100");
    emulator.resize(6, 1).expect("shorter");
    assert_eq!(history(&emulator), vec![true, false]);
}

#[test]
fn alternate_screen_has_its_own_flags() {
    let mut emulator = emu(4, 2, "abcde");
    assert!(!emulator.alternate_screen());
    feed(&mut emulator, "\x1b[?1049h");
    assert!(emulator.alternate_screen());
    assert_eq!(flags(&emulator), "00");
    feed(&mut emulator, "\x1b[?1049l");
    assert!(!emulator.alternate_screen());
    assert_eq!(flags(&emulator), "10");
}
