//! TV-53 to TV-56: a copy never ends silently or late.

use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};

use super::lab::{Lab, NONE, SHIFT};

const LOST: (&str, &str) = (
    "Selection not copied",
    "Some of the selected text is no longer available.",
);

/// A copy of history rows the viewer has never seen: it waits for pages.
fn copying() -> Lab {
    let mut lab = Lab::numbered(20, 4, 300);
    lab.drag((0, 3), (1, 3));
    lab.key(KeyName::Home, SHIFT);
    lab.answer();
    lab.mouse(MouseAction::Press, MouseButton::Left, (0, 0), true);
    lab.mouse(MouseAction::Release, MouseButton::Left, (0, 0), true);
    lab.copy();
    assert!(lab.query.is_some() && lab.writes.is_empty());
    lab
}

#[test]
fn tv_31_cached_history_rows_are_read_again_from_the_runner() {
    let mut lab = Lab::numbered(20, 4, 300);
    lab.key(KeyName::Home, SHIFT);
    lab.answer();
    lab.drag((0, 0), (19, 1));
    lab.copy();
    assert!(lab.query.is_some() && lab.writes.is_empty());
    lab.answer();
    assert_eq!(lab.writes, ["l0\nl1"]);
    assert!(lab.notices.is_empty());
}

#[test]
fn tv_53_a_stale_result_only_asks_again() {
    let mut lab = copying();
    lab.drag((0, 2), (19, 3));
    lab.notices.clear();
    lab.copy();
    lab.answer();
    assert_eq!(lab.writes, ["l2\nl3"]);
    assert!(lab.notices.is_empty(), "{:?}", lab.notices);
}

#[test]
fn tv_54_a_failed_or_empty_result_reports_the_copy() {
    for (case, response) in [("failed", None), ("no-rows", Some(vec![0, 0, 0]))] {
        let mut lab = copying();
        lab.query = None;
        let outputs = lab
            .viewer
            .query_result("scrollback_before", response.as_deref());
        lab.absorb(outputs);
        assert_eq!(lab.notices, [LOST], "case={case}");
        assert!(lab.writes.is_empty(), "case={case}");
    }
}

#[test]
fn tv_54_tv_56_a_cleared_history_reports_the_copy() {
    let mut lab = copying();
    lab.out("\x1b[3J");
    assert!(lab.notices.is_empty(), "TV-56: load has no effects");
    lab.answer();
    assert_eq!(lab.notices, [LOST]);
    assert!(lab.writes.is_empty());
}

#[test]
fn tv_55_later_input_ends_the_copy_before_it_can_overwrite() {
    let cases = [
        (
            "key",
            InputEvent::Key {
                name: KeyName::Enter,
                shift: false,
                ctrl: false,
                alt: false,
                meta: false,
            },
        ),
        (
            "paste",
            InputEvent::Paste {
                text: "p".to_owned(),
            },
        ),
    ];
    for (case, event) in cases {
        let mut lab = copying();
        lab.send(event);
        assert_eq!(lab.notices, [LOST], "case={case}");
        lab.answer();
        assert!(lab.writes.is_empty(), "case={case}");
    }
    let mut lab = copying();
    lab.mouse(MouseAction::Press, MouseButton::Left, (3, 3), false);
    assert_eq!(lab.notices, [LOST], "case=press");
    let mut lab = copying();
    lab.key(KeyName::PageDown, SHIFT);
    lab.key(KeyName::Escape, NONE);
    assert_eq!(lab.notices, [LOST], "a scroll key alone keeps the copy");
}

#[test]
fn tv_55_a_newer_program_write_wins() {
    let mut lab = copying();
    lab.out("\x1b]52;c;aGk=\x07");
    lab.answer();
    assert_eq!(lab.writes, ["hi"]);
    assert_eq!(lab.notices, [LOST]);
}

#[test]
fn tv_54_a_refused_query_reports_the_copy() {
    let mut lab = copying();
    lab.query = None;
    lab.viewer.query_refused();
    lab.wheel(MouseButton::WheelDown);
    assert_eq!(lab.notices, [LOST]);
}
