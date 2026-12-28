//! TV-23, TV-28 to TV-36: copied text and program clipboard writes.

use lattice_input_events::{KeyName, MouseButton};

use super::lab::{Lab, SHIFT};
use lattice_terminal_emulator::MAX_CLIPBOARD_TEXT_BYTES;

#[test]
fn tv_23_tv_30_rows_join_with_lf_except_after_a_wrapped_row() {
    let cases = [
        ("hard-rows", "one  \r\ntwo", "one\ntwo"),
        ("wrapped", "abcdefghij", "abcdefghij"),
        ("wrapped-blank", "abcdefg hij", "abcdefg hij"),
        ("wrapped-blanks", "abcdef    hij", "abcdef    hij"),
        ("wide-early-wrap", "abcdefg\u{6f22}x", "abcdefg\u{6f22}x"),
        (
            "wide-gap-after-blank",
            "abcdef \u{6f22}x",
            "abcdef \u{6f22}x",
        ),
    ];
    for (case, input, want) in cases {
        let mut lab = Lab::new(8, 3);
        lab.out(input);
        lab.drag((0, 0), (7, 1));
        assert!(lab.copy().is_empty(), "case={case}");
        assert_eq!(lab.writes, [want], "case={case}");
        assert!(lab.view().selection.is_some(), "TV-28: case={case}");
    }
}

#[test]
fn tv_29_copy_without_a_selection_does_nothing() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel_3(MouseButton::WheelUp);
    assert!(lab.copy().is_empty());
    assert!(lab.writes.is_empty());
    assert_eq!(lab.view().scrolled_rows, 3, "TV-9");
}

#[test]
fn tv_31_uncached_rows_are_fetched_before_the_write() {
    let mut lab = Lab::numbered(20, 4, 300);
    lab.drag((0, 3), (1, 3));
    lab.key(KeyName::Home, SHIFT);
    lab.answer();
    let left = MouseButton::Left;
    let press = lattice_input_events::MouseAction::Press;
    lab.mouse(press, left, (0, 0), true);
    lab.mouse(
        lattice_input_events::MouseAction::Release,
        left,
        (0, 0),
        true,
    );
    lab.copy();
    assert!(lab.writes.is_empty(), "rows are still missing");
    lab.answer();
    let want: Vec<String> = (0..299).map(|line| format!("l{line}")).collect();
    assert_eq!(lab.writes, [format!("{}\nl", want.join("\n"))]);
}

#[test]
fn tv_32_a_selection_over_the_limit_writes_nothing() {
    let line = "x".repeat(99);
    let rows = u32::try_from(MAX_CLIPBOARD_TEXT_BYTES / 100 + 8).expect("small");
    let mut lab = Lab::new(100, 4);
    lab.out(&vec![line; rows as usize].join("\r\n"));
    lab.drag((0, 0), (98, 3));
    lab.key(KeyName::Home, SHIFT);
    lab.answer();
    let left = MouseButton::Left;
    lab.mouse(lattice_input_events::MouseAction::Press, left, (0, 0), true);
    lab.copy();
    lab.answer();
    assert!(lab.writes.is_empty());
    let want = ("Selection not copied", "The selected text is over 64 KB.");
    assert_eq!(lab.notices, [want]);
}

#[test]
fn tv_45_a_selection_of_only_blanks_writes_nothing() {
    let mut lab = Lab::new(8, 3);
    lab.out("a\r\n\r\nb");
    for (case, from, to) in [("one-row", (2, 0), (5, 0)), ("rows", (2, 0), (5, 1))] {
        lab.drag(from, to);
        assert!(lab.view().selection.is_some(), "case={case}");
        lab.copy();
        assert!(lab.writes.is_empty(), "case={case}");
        assert!(lab.notices.is_empty(), "case={case}");
    }
}

#[test]
fn the_copy_limit_leaves_room_for_the_length_prefix() {
    let text = "a".repeat(MAX_CLIPBOARD_TEXT_BYTES);
    let payload = postcard::to_allocvec(&text).expect("encodes");
    assert_eq!(payload.len(), 65_536);
}

#[test]
fn tv_36_only_a_later_clipboard_write_is_copied() {
    let mut lab = Lab::new(20, 4);
    lab.out("\x1b]52;c;aGk=\x07");
    assert_eq!(lab.answer(), 1);
    assert_eq!(lab.writes, ["hi"]);
    let mut late = Lab {
        runner: lab.runner,
        viewer: crate::ViewerLogic::new(),
        query: None,
        writes: Vec::new(),
        notices: Vec::new(),
    };
    late.load();
    assert!(late.query.is_none(), "the first state is the baseline");
    late.out("\x1b]52;c;eW8=\x07");
    late.answer();
    assert_eq!(late.writes, ["yo"]);
}

#[test]
fn a_clipboard_write_waits_for_the_pending_page() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel(MouseButton::WheelUp);
    assert_eq!(
        lab.query.as_ref().map(|q| q.method()),
        Some("scrollback_before")
    );
    lab.out("\x1b]52;c;aGk=\x07");
    lab.answer();
    assert_eq!(lab.writes, ["hi"]);
}
