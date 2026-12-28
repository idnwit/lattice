//! TV-20 to TV-26: the local selection.

use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};
use lattice_view_tree::CellRange;

use super::lab::{Lab, NONE};

fn range(start_row: u32, start_col: u32, end_row: u32, end_col: u32) -> Option<CellRange> {
    Some(CellRange {
        start_row,
        start_col,
        end_row,
        end_col,
    })
}

#[test]
fn a_drag_selects_from_press_to_pointer_in_either_direction() {
    let mut lab = Lab::numbered(20, 4, 4);
    lab.drag((1, 0), (0, 2));
    assert_eq!(lab.view().selection, range(0, 1, 2, 1));
    lab.drag((0, 2), (1, 0));
    assert_eq!(lab.view().selection, range(0, 1, 2, 1));
    assert!(lab.writes.is_empty(), "TV-26");
}

#[test]
fn a_press_without_motion_selects_nothing_and_shift_extends() {
    let mut lab = Lab::new(20, 4);
    lab.out("hello world");
    let left = MouseButton::Left;
    lab.mouse(MouseAction::Press, left, (2, 0), false);
    lab.release((2, 0));
    assert_eq!(lab.view().selection, None);
    lab.drag((0, 0), (2, 0));
    lab.mouse(MouseAction::Press, left, (7, 0), true);
    lab.mouse(MouseAction::Release, left, (7, 0), true);
    assert_eq!(lab.view().selection, range(0, 0, 0, 8));
}

#[test]
fn tv_21_a_boundary_never_splits_a_wide_cell() {
    let mut lab = Lab::new(10, 2);
    lab.out("\u{6f22}a\u{5b57}b");
    lab.drag((1, 0), (3, 0));
    assert_eq!(lab.view().selection, range(0, 0, 0, 5));
    lab.drag((0, 0), (1, 0));
    assert_eq!(lab.view().selection, None, "both columns are one cell");
}

#[test]
fn tv_20_scrolling_and_new_output_keep_the_selected_rows() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.drag((0, 1), (2, 1));
    lab.out("\r\nnew");
    assert_eq!(lab.view().selection, range(0, 0, 0, 3));
    lab.wheel_3(MouseButton::WheelUp);
    lab.answer();
    assert_eq!(lab.view().selection, range(3, 0, 3, 3));
    lab.copy();
    lab.answer();
    assert_eq!(lab.writes, ["l17"]);
}

#[test]
fn tv_25_a_press_a_delivered_key_or_changed_content_clears_it() {
    type Clear = fn(&mut Lab);
    let cases: [(&str, Clear, bool); 6] = [
        (
            "press",
            |lab| {
                lab.mouse(MouseAction::Press, MouseButton::Left, (0, 0), false);
            },
            false,
        ),
        (
            "key",
            |lab| {
                lab.key(KeyName::Enter, NONE);
            },
            false,
        ),
        ("changed-row", |lab| lab.out("\x1b[1;1Hzz"), false),
        (
            "changed-history-row",
            |lab| {
                lab.out("\x1b[1;1Hzz\x1b[4;1H\r\n\r\n");
                lab.wheel_3(MouseButton::WheelUp);
                lab.answer();
            },
            false,
        ),
        ("other-row", |lab| lab.out("\x1b[4;1Hzz"), true),
        (
            "scroll-key",
            |lab| {
                lab.key(KeyName::PageUp, super::lab::SHIFT);
            },
            true,
        ),
    ];
    for (case, clear, kept) in cases {
        let mut lab = Lab::numbered(20, 4, 4);
        lab.drag((0, 0), (1, 0));
        clear(&mut lab);
        lab.wheel_3(MouseButton::WheelUp);
        lab.answer();
        assert_eq!(lab.view().selection.is_some(), kept, "case={case}");
    }
}

/// The copy of what a double or triple click selects.
fn clicked(cols: u32, output: &str, count: u32, at: (u32, u32)) -> Option<String> {
    let mut lab = Lab::new(cols, 4);
    lab.out(output);
    lab.multi(count, at);
    lab.release(at);
    lab.copy();
    lab.writes.pop()
}

#[test]
fn tv_39_tv_44_a_double_click_selects_the_word() {
    let cases = [
        ("middle", "see (a/b-c.rs) now", (8, 0), Some("a/b-c.rs")),
        ("break-cell", "see (a/b-c.rs) now", (4, 0), None),
        ("blank", "see (a/b-c.rs) now", (3, 0), None),
        ("past-end", "hi", (9, 0), None),
        (
            "wide",
            "x \u{6f22}\u{5b57} y",
            (3, 0),
            Some("\u{6f22}\u{5b57}"),
        ),
        (
            "wrapped",
            "aaaaaaaaaaaaaaaaaabcdef z",
            (1, 1),
            Some("aaaaaaaaaaaaaaaaaabcdef"),
        ),
        (
            "wide-wrap",
            "aaaaaaaaaaaaaaaaaaa\u{6f22}b z",
            (0, 1),
            Some("aaaaaaaaaaaaaaaaaaa\u{6f22}b"),
        ),
    ];
    for (case, output, at, want) in cases {
        assert_eq!(clicked(20, output, 2, at).as_deref(), want, "case={case}");
    }
}

#[test]
fn tv_39_a_triple_click_selects_the_logical_line() {
    let output = "one\r\nabcdefghij k\r\ntwo";
    for row in [1, 2] {
        assert_eq!(
            clicked(8, output, 3, (1, row)).as_deref(),
            Some("abcdefghij k"),
            "row={row}"
        );
    }
}

#[test]
fn tv_41_a_drag_after_a_multi_press_extends_by_units() {
    let cases = [
        ("word-forward", 2, (7, 0), (12, 0), "beta gamma"),
        ("word-backward", 2, (12, 0), (7, 0), "beta gamma"),
        ("word-to-blank", 2, (7, 0), (10, 0), "beta"),
        ("line-down", 3, (7, 0), (0, 1), "alpha beta gamma\nsecond"),
    ];
    for (case, count, from, to, want) in cases {
        let mut lab = Lab::new(20, 4);
        lab.out("alpha beta gamma\r\nsecond");
        lab.multi(count, from);
        lab.mouse(MouseAction::Motion, MouseButton::Left, to, false);
        lab.release(to);
        lab.copy();
        assert_eq!(lab.writes, [want], "case={case}");
    }
}

#[test]
fn tv_40_a_program_that_owns_the_mouse_gets_no_selection() {
    let mut lab = Lab::new(20, 4);
    lab.out("\x1b[?1000hhello world");
    lab.mouse(MouseAction::Press, MouseButton::Left, (1, 0), false);
    let actions = lab.send(InputEvent::MultiPress {
        count: 2,
        col: 1,
        row: 0,
    });
    assert!(actions.is_empty());
    assert_eq!(lab.view().selection, None);
}

#[test]
fn tv_24_a_wheel_during_a_drag_scrolls_and_extends() {
    let mut lab = Lab::numbered(20, 4, 20);
    let left = MouseButton::Left;
    lab.mouse(MouseAction::Press, left, (1, 2), false);
    let up = lab.wheel_3(MouseButton::WheelUp);
    assert!(up.is_empty());
    assert_eq!(lab.view().scrolled_rows, 3);
    assert_eq!(lab.view().selection, range(0, 0, 3, 20), "head follows");
    lab.answer();
    for _ in 0..3 {
        lab.mouse(MouseAction::Wheel, MouseButton::WheelDown, (1, 3), false);
    }
    assert_eq!(lab.view().scrolled_rows, 0);
    assert_eq!(lab.view().selection, range(2, 1, 3, 2));
}

#[test]
fn tv_43_a_wheel_during_a_drag_never_reaches_the_program() {
    let cases = [
        ("mouse-program", "\x1b[?1000h"),
        ("alternate", "\x1b[?1049h"),
    ];
    for (case, mode) in cases {
        let mut lab = Lab::numbered(20, 4, 20);
        lab.out(mode);
        lab.mouse(MouseAction::Press, MouseButton::Left, (1, 2), true);
        let actions = lab.mouse(MouseAction::Wheel, MouseButton::WheelUp, (0, 0), false);
        assert!(actions.is_empty(), "case={case}");
    }
}

// The host repeats a cell only when a drag leaves the grid (VT-71), so that
// motion selects the press cell; a plain click still selects nothing.
#[test]
fn a_motion_at_the_press_cell_selects_that_cell() {
    let mut lab = Lab::new(20, 4);
    lab.out("hello");
    lab.drag((1, 0), (1, 0));
    lab.copy();
    assert_eq!(lab.writes, ["e"], "case=left-the-grid");
    lab.mouse(MouseAction::Press, MouseButton::Left, (2, 0), false);
    lab.release((2, 0));
    assert_eq!(lab.view().selection, None, "case=click");
}
