//! TV-20 to TV-26: the local selection.

use lattice_input_events::{KeyName, MouseAction, MouseButton};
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
    lab.drag((2, 0), (2, 0));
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
    lab.wheel(MouseButton::WheelUp);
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
                lab.wheel(MouseButton::WheelUp);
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
        lab.wheel(MouseButton::WheelUp);
        lab.answer();
        assert_eq!(lab.view().selection.is_some(), kept, "case={case}");
    }
}
