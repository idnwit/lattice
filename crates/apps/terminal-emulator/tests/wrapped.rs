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
        .wrap_widths()
        .into_iter()
        .map(|width| if width > 0 { '1' } else { '0' })
        .collect()
}

fn history(emulator: &Emulator) -> Vec<bool> {
    let meta = emulator.scrollback_meta();
    emulator
        .scrollback_before(meta.epoch(), meta.next_seq(), 64)
        .expect("page")
        .rows()
        .iter()
        .map(|row| row.wrap_width() > 0)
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

#[test]
fn tv_47_a_wrapped_row_keeps_the_width_it_wrapped_at() {
    let mut emulator = emu(4, 3, "abcdefgh\r\nx");
    emulator.resize(6, 3).expect("wider");
    assert_eq!(emulator.wrap_widths(), [4, 0, 0]);
}

#[test]
fn tv_48_a_resize_that_cuts_text_or_the_next_row_ends_the_wrap() {
    let cases = [
        ("cuts-text", "abcdefgh", (2, 3), "000"),
        ("cuts-blanks", "ab   fgh", (4, 3), "100"),
    ];
    for (case, input, (cols, rows), want) in cases {
        let mut emulator = emu(5, 3, input);
        emulator.resize(cols, rows).expect("resize");
        assert_eq!(flags(&emulator), want, "case={case}");
    }
    let mut emulator = emu(4, 3, "abcde\x1b[1;1H");
    emulator.resize(4, 1).expect("shorter");
    assert_eq!(flags(&emulator), "0");
}

#[test]
fn tv_52_a_moved_row_that_lost_its_next_row_is_not_wrapped() {
    let cases = [
        ("delete-line", "xx\r\nabcde\x1b[1;2r\x1b[1;1H\x1b[M", "000"),
        ("region-feed", "xx\r\nabcde\x1b[1;2r\x1b[2;1H\n", "000"),
    ];
    for (case, input, want) in cases {
        let got = flags(&emu(4, 4, input));
        assert_eq!(got.get(..3), Some(want), "case={case}");
    }
}

#[test]
fn tv_52_a_region_scroll_up_unwraps_the_last_moved_row() {
    let emulator = emu(4, 5, "\x1b[3;1Habcdef\x1b[1;3r\x1b[S");
    assert_eq!(flags(&emulator), "00000");
}
