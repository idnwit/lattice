//! Visible screen, title, mode, and reply behavior tests.

#![expect(
    clippy::expect_used,
    reason = "integration tests construct fixed valid fixtures with expect"
)]

use std::time::Duration;

use lattice_terminal_emulator::{Emulator, Publication};
use lattice_terminal_grid::{
    ATTR_BOLD, ATTR_DIM, ATTR_INVERSE, ATTR_ITALIC, ATTR_UNDERLINE, Color, CursorShape, Snapshot,
};

fn emu(cols: u32, rows: u32) -> Emulator {
    Emulator::new(cols, rows).expect("valid emulator size")
}

fn feed(emulator: &mut Emulator, bytes: &[u8]) {
    emulator
        .feed(bytes, Duration::ZERO)
        .expect("fixed fixture bytes parse");
}

fn row_text(snapshot: &Snapshot, row: usize) -> String {
    snapshot
        .rows()
        .get(row)
        .expect("row exists")
        .runs()
        .iter()
        .map(|run| run.text())
        .collect()
}

fn texts(emulator: &Emulator) -> Vec<String> {
    let snapshot = emulator.snapshot().expect("valid snapshot");
    (0..snapshot.rows().len())
        .map(|row| row_text(&snapshot, row))
        .collect()
}

#[test]
fn text_writes_rows_and_cursor() {
    let mut e = emu(6, 3);
    feed(&mut e, b"ab\r\ncd");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "ab");
    assert_eq!(row_text(&snapshot, 1), "cd");
    assert_eq!(row_text(&snapshot, 2), "");
    assert_eq!((snapshot.cursor().row(), snapshot.cursor().col()), (1, 2));
    assert!(snapshot.cursor().visible());
    assert_eq!(snapshot.cursor().shape(), CursorShape::Default);
    assert!(!snapshot.cursor().blink());
}

#[test]
fn pending_wrap_waits_for_next_print() {
    let mut e = emu(3, 2);
    feed(&mut e, b"abc");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "abc");
    assert_eq!((snapshot.cursor().row(), snapshot.cursor().col()), (0, 2));
    feed(&mut e, b"d");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "abc");
    assert_eq!(row_text(&snapshot, 1), "d");
    assert_eq!((snapshot.cursor().row(), snapshot.cursor().col()), (1, 1));
}

#[test]
fn wide_glyph_occupies_two_cells_and_cleans_up() {
    let mut e = emu(5, 1);
    feed(&mut e, "界a".as_bytes());
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "界a");
    assert_eq!(snapshot.cursor().col(), 3);
    feed(&mut e, b"\x1b[1;1Hx");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "x a");
    feed(&mut e, b"\x1b[1;2H\xe7\x95\x8c");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "x界");
}

#[test]
fn combining_attaches_and_isolated_zero_width_is_discarded() {
    let mut e = emu(6, 1);
    feed(&mut e, "\u{301}a".as_bytes());
    assert_eq!(texts(&e)[0], "a");
    feed(&mut e, b"\r\x1b[1;1H");
    feed(&mut e, "e\u{301}x".as_bytes());
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "e\u{301}x");
    assert_eq!(snapshot.cursor().col(), 2);
}

#[test]
fn sgr_colors_and_attribute_bits() {
    let mut e = emu(20, 1);
    feed(
        &mut e,
        b"\x1b[1;2;3;4;7;31mX\x1b[0mY\x1b[38;5;200mZ\x1b[48;2;1;2;3;90mW",
    );
    let snapshot = e.snapshot().expect("valid snapshot");
    let runs = snapshot.rows().first().expect("row").runs();
    let x = runs.first().expect("x run");
    assert_eq!(x.text(), "X");
    assert_eq!(x.fg(), Color::Palette(1));
    assert_eq!(
        x.attrs(),
        ATTR_BOLD | ATTR_DIM | ATTR_ITALIC | ATTR_UNDERLINE | ATTR_INVERSE
    );
    let y = runs.get(1).expect("y run");
    assert_eq!(y.text(), "Y");
    assert_eq!(
        (y.fg(), y.bg(), y.attrs()),
        (Color::Default, Color::Default, 0)
    );
    let z = runs.get(2).expect("z run");
    assert_eq!(z.fg(), Color::Palette(200));
    let w = runs.get(3).expect("w run");
    assert_eq!(w.fg(), Color::Palette(8));
    assert_eq!(w.bg(), Color::Rgb { r: 1, g: 2, b: 3 });
}

#[test]
fn sgr_resets_and_extended_color_forms() {
    let mut e = emu(20, 1);
    feed(
        &mut e,
        b"\x1b[1;2;3;4;7mA\x1b[22;23;24;27mB\x1b[38:2:1:2:3;48:5:200mC\x1b[39;49mD",
    );
    let snapshot = e.snapshot().expect("valid snapshot");
    let runs = snapshot.rows().first().expect("row").runs();
    assert_eq!(runs.get(1).expect("b").attrs(), 0);
    let c = runs.get(2).expect("c");
    assert_eq!(c.fg(), Color::Rgb { r: 1, g: 2, b: 3 });
    assert_eq!(c.bg(), Color::Palette(200));
    let d = runs.get(3).expect("d");
    assert_eq!((d.fg(), d.bg()), (Color::Default, Color::Default));
}

#[test]
fn control_cr_lf_bs_and_tabs() {
    let mut e = emu(20, 3);
    feed(&mut e, b"a\tb\r\nc\x08d\x08\x08");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "a       b");
    assert_eq!(row_text(&snapshot, 1), "d");
    assert_eq!((snapshot.cursor().row(), snapshot.cursor().col()), (1, 0));
}

#[test]
fn tab_stops_clamp_to_last_column() {
    let mut e = emu(10, 1);
    feed(&mut e, b"12345678\tX");
    assert_eq!(texts(&e)[0], "12345678 X");
}

#[test]
fn decstbm_scroll_region_and_reverse_index() {
    let mut e = emu(4, 5);
    feed(&mut e, b"0\r\n1\r\n2\r\n3\r\n4");
    feed(&mut e, b"\x1b[2;4r");
    feed(&mut e, b"\x1b[4;1H\n");
    assert_eq!(texts(&e), vec!["0", "2", "3", "", "4"]);
    feed(&mut e, b"\x1b[2;1H\x1bM");
    assert_eq!(texts(&e), vec!["0", "", "2", "3", "4"]);
    feed(&mut e, b"\x1b[2S");
    assert_eq!(texts(&e), vec!["0", "3", "", "", "4"]);
    feed(&mut e, b"\x1b[1T");
    assert_eq!(texts(&e), vec!["0", "", "3", "", "4"]);
    assert_eq!(e.scrollback_meta().next_seq(), 0);
}

#[test]
fn insert_delete_lines_and_cells_erase() {
    let mut e = emu(5, 4);
    feed(&mut e, b"abcde\r\nfghij\r\nklmno\r\npqrst");
    feed(&mut e, b"\x1b[2;1H\x1b[1L");
    assert_eq!(texts(&e), vec!["abcde", "", "fghij", "klmno"]);
    feed(&mut e, b"\x1b[2M");
    assert_eq!(texts(&e), vec!["abcde", "klmno", "", ""]);
    feed(&mut e, b"\x1b[1;2H\x1b[2@");
    assert_eq!(texts(&e)[0], "a  bc");
    feed(&mut e, b"\x1b[1;3H\x1b[2P");
    assert_eq!(texts(&e)[0], "a c");
    feed(&mut e, b"\x1b[1;2H\x1b[3X");
    assert_eq!(texts(&e)[0], "a");
    feed(&mut e, b"\x1b[2;2H\x1b[K");
    assert_eq!(texts(&e)[1], "k");
    feed(&mut e, b"\x1b[1;1H\x1b[J");
    assert_eq!(texts(&e), vec!["", "", "", ""]);
}

#[test]
fn cursor_save_restore_and_visibility_shape_blink() {
    let mut e = emu(8, 3);
    feed(&mut e, b"ab\x1b[2;3H\x1b7\x1b[3;5H\x1b8X");
    assert_eq!(texts(&e)[0], "ab");
    assert_eq!(texts(&e)[1], "  X");
    feed(&mut e, b"\x1b[?25l\x1b[2 q");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert!(!snapshot.cursor().visible());
    assert_eq!(snapshot.cursor().shape(), CursorShape::Block);
    assert!(!snapshot.cursor().blink());
    feed(&mut e, b"\x1b[?25h\x1b[1 q");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert!(snapshot.cursor().visible());
    assert_eq!(snapshot.cursor().shape(), CursorShape::Block);
    assert!(snapshot.cursor().blink());
    feed(&mut e, b"\x1b[5 q");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(snapshot.cursor().shape(), CursorShape::Bar);
    assert!(snapshot.cursor().blink());
}

#[test]
fn origin_mode_positions_within_scroll_region() {
    let mut e = emu(6, 5);
    feed(&mut e, b"\x1b[2;4r\x1b[?6h\x1b[1;1HX\x1b[2;1HY");
    assert_eq!(texts(&e), vec!["", "X", "Y", "", ""]);
    feed(&mut e, b"\x1b[?6l\x1b[1;1HZ");
    assert_eq!(texts(&e)[0], "Z");
}

#[test]
fn autowrap_disabled_overwrites_last_column() {
    let mut e = emu(4, 2);
    feed(&mut e, b"\x1b[?7labcde");
    assert_eq!(texts(&e), vec!["abce", ""]);
}

#[test]
fn report_da_and_cpr_emit_reply_bytes() {
    let mut e = emu(10, 3);
    feed(&mut e, b"ab\x1b[6n\x1b[5n\x1b[c\x1b[0c");
    assert_eq!(e.take_replies(), b"\x1b[1;3R\x1b[0n\x1b[?6c\x1b[?6c");
    assert!(e.take_replies().is_empty());
}

#[test]
fn alternate_screen_restores_main_and_excludes_scrollback() {
    let mut e = emu(6, 2);
    feed(&mut e, b"main");
    feed(&mut e, b"\x1b[?1049hALT\r\nB");
    assert_eq!(texts(&e), vec!["ALT", "B"]);
    feed(&mut e, b"\r\nC\r\nD\r\nE");
    assert_eq!(e.scrollback_meta().next_seq(), 0);
    feed(&mut e, b"\x1b[3J");
    let before = e.scrollback_meta();
    assert_eq!(before.epoch(), 0);
    feed(&mut e, b"\x1b[?1049l");
    assert_eq!(texts(&e)[0], "main");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(snapshot.cursor().row(), 0);
    assert_eq!(snapshot.cursor().col(), 4);
    assert_eq!(e.scrollback_meta().epoch(), 0);
}

#[test]
fn erase_saved_outside_alt_clears_scrollback_and_epoch() {
    let mut e = emu(6, 1);
    feed(&mut e, b"1\r\n2\r\n3");
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (0, 0, 2)
    );
    feed(&mut e, b"\x1b[3J");
    let meta = e.scrollback_meta();
    assert_eq!(
        (meta.epoch(), meta.oldest_seq(), meta.next_seq()),
        (1, 2, 2)
    );
    feed(&mut e, b"\x1b[?1049h\x1b[3J\x1b[?1049l");
    assert_eq!(e.scrollback_meta().epoch(), 1);
}

#[test]
fn linefeed_push_and_ris_reset() {
    let mut e = emu(5, 2);
    feed(&mut e, b"1\r\n2\r\n3\x1b[?25l\x1b[?1049h");
    feed(&mut e, b"\x1bc");
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "");
    assert!(snapshot.cursor().visible());
    assert!(!e.application_cursor());
    assert!(!e.bracketed_paste());
}

#[test]
fn osc_title_sanitizes_and_truncates() {
    let mut e = emu(4, 1);
    feed(&mut e, b"\x1b]0;build;step\x07");
    assert_eq!(e.title(), "build;step");
    feed(&mut e, b"\x1b]2;a\x01b\x7f\xc2\x85c\x1b\\");
    assert_eq!(e.title(), "abc");
    feed(&mut e, b"\x1b]2;\x07");
    assert_eq!(e.title(), "");
    feed(&mut e, b"\x1b]1;ignored\x07");
    assert_eq!(e.title(), "");
}

#[test]
fn osc_title_truncates_at_utf8_boundary_and_is_lossy() {
    let mut e = emu(4, 1);
    let title = "é".repeat(600);
    let mut bytes = b"\x1b]2;".to_vec();
    bytes.extend_from_slice(title.as_bytes());
    bytes.push(0x07);
    feed(&mut e, &bytes);
    assert_eq!(e.title().len(), 1024);
    assert_eq!(e.title().chars().count(), 512);
    feed(&mut e, b"\x1b]2;ok\xffz\x07");
    assert_eq!(e.title(), "ok\u{fffd}z");
}

#[test]
fn c1_controls_do_not_print_and_title_strips_them() {
    let mut e = emu(4, 2);
    feed(&mut e, "a\u{009b}b\u{0085}".as_bytes());
    assert_eq!(texts(&e)[0], "ab");
    feed(&mut e, b"\x1b]2;x\xc2\x80y\x07");
    assert_eq!(e.title(), "xy");
}

#[test]
fn input_modes_track_app_cursor_keypad_paste_and_mouse() {
    let mut e = emu(10, 2);
    assert!(!e.application_cursor());
    assert!(!e.application_keypad());
    assert!(!e.bracketed_paste());
    assert_eq!(e.mouse_mode().as_str(), "none");
    assert_eq!(e.mouse_encoding().as_str(), "legacy");
    feed(&mut e, b"\x1b[?1h\x1b=\x1b[?2004h\x1b[?1002h\x1b[?1006h");
    assert!(e.application_cursor());
    assert!(e.application_keypad());
    assert!(e.bracketed_paste());
    assert_eq!(e.mouse_mode().as_str(), "button_motion");
    assert_eq!(e.mouse_encoding().as_str(), "sgr");
    feed(&mut e, b"\x1b[?1l\x1b>\x1b[?2004l\x1b[?1002l\x1b[?1006l");
    assert!(!e.application_cursor());
    assert!(!e.application_keypad());
    assert!(!e.bracketed_paste());
    assert_eq!(e.mouse_mode().as_str(), "none");
    assert_eq!(e.mouse_encoding().as_str(), "legacy");
}

#[test]
fn full_screen_tui_script_renders_alt_and_status_line() {
    let mut e = emu(12, 4);
    feed(&mut e, b"shell\r\n");
    let script = b"\x1b[?1049h\x1b[?25l\x1b[38;5;196mTOP\x1b[0m\x1b[4;1H\x1b[7m status \x1b[0m\x1b[2;1Hline \xe7\x95\x8c\x1b[?25h\x1b]2;htop\x07";
    feed(&mut e, script);
    let snapshot = e.snapshot().expect("valid snapshot");
    assert_eq!(row_text(&snapshot, 0), "TOP");
    assert_eq!(
        snapshot
            .rows()
            .first()
            .expect("row")
            .runs()
            .first()
            .expect("run")
            .fg(),
        Color::Palette(196)
    );
    assert_eq!(row_text(&snapshot, 1), "line 界");
    assert_eq!(row_text(&snapshot, 3), " status ");
    assert_eq!(
        snapshot
            .rows()
            .get(3)
            .expect("row")
            .runs()
            .first()
            .expect("run")
            .attrs(),
        ATTR_INVERSE
    );
    assert_eq!((snapshot.cursor().row(), snapshot.cursor().col()), (1, 7));
    assert_eq!(e.title(), "htop");
    let publication = e.publication(Duration::ZERO).expect("publishes");
    assert!(matches!(publication, Publication::Patch(_)));
}
