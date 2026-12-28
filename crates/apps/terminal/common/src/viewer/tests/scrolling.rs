//! TV-4 to TV-19: scroll position and history paging.

use lattice_input_events::{InputEvent, KeyName, MouseButton};

use super::lab::{Lab, NONE, SHIFT};

#[test]
fn tv_7_tv_8_each_wheel_scrolls_one_row_and_returns_to_live() {
    let mut lab = Lab::numbered(20, 4, 20);
    assert_eq!(lab.view().scrolled_rows, 0);
    assert!(lab.wheel_3(MouseButton::WheelUp).is_empty(), "no intent");
    lab.answer();
    let view = lab.view();
    assert_eq!(view.lines, ["l13", "l14", "l15", "l16"]);
    assert_eq!(
        (view.scrolled_rows, view.cursor_visible),
        (3, false),
        "TV-14"
    );
    lab.wheel_3(MouseButton::WheelDown);
    assert_eq!(lab.view().scrolled_rows, 0);
    assert!(lab.view().cursor_visible);
}

#[test]
fn tv_4_tv_5_shift_keys_scroll_the_main_screen() {
    let mut lab = Lab::numbered(20, 4, 200);
    let cases = [
        (KeyName::PageUp, 3),
        (KeyName::PageUp, 6),
        (KeyName::PageDown, 3),
        (KeyName::Home, 196),
        (KeyName::End, 0),
    ];
    for (name, scrolled) in cases {
        assert!(lab.key(name.clone(), SHIFT).is_empty(), "case={name:?}");
        lab.answer();
        assert_eq!(lab.view().scrolled_rows, scrolled, "case={name:?}");
    }
}

#[test]
fn tv_6_the_alternate_screen_passes_the_scroll_keys() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.out("\x1b[?1049h");
    for name in [
        KeyName::PageUp,
        KeyName::PageDown,
        KeyName::Home,
        KeyName::End,
    ] {
        let actions = lab.key(name.clone(), SHIFT);
        assert_eq!(actions.len(), 1, "case={name:?}");
        assert_eq!(actions[0].method(), "key", "case={name:?}");
    }
}

#[test]
fn tv_9_tv_10_keys_paste_and_press_return_to_live() {
    let paste = InputEvent::Paste {
        text: "x".to_owned(),
    };
    let key = InputEvent::Key {
        name: KeyName::Enter,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };
    for (case, event, intents) in [
        ("key", key, 1),
        ("paste", paste, 1),
        ("press", InputEvent::Press, 0),
    ] {
        let mut lab = Lab::numbered(20, 4, 20);
        lab.wheel(MouseButton::WheelUp);
        assert_eq!(lab.send(event).len(), intents, "case={case}");
        assert_eq!(lab.view().scrolled_rows, 0, "case={case}");
    }
}

#[test]
fn tv_13_new_output_moves_nothing_while_scrolled() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel_3(MouseButton::WheelUp);
    lab.answer();
    let before = lab.view().lines;
    lab.out("\r\nl20\r\nl21");
    lab.answer();
    let view = lab.view();
    assert_eq!(view.lines, before);
    assert_eq!((view.scrolled_rows, view.new_rows), (5, 2));
    lab.out("\r\n".repeat(10).as_str());
    lab.answer();
    assert_eq!(lab.view().lines, before, "rows that left the live screen");
}

#[test]
fn tv_11_alternate_screen_columns_and_epoch_return_to_live() {
    for (case, bytes, cols) in [
        ("alternate", "\x1b[?1049h", 20),
        ("erase-history", "\x1b[3J", 20),
        ("columns", "", 10),
    ] {
        let mut lab = Lab::numbered(20, 4, 20);
        lab.wheel(MouseButton::WheelUp);
        let resize = crate::TermResizeRequest::new(cols, 4).encode();
        lab.runner.intent("resize", &resize).expect("resize");
        lab.out(bytes);
        assert_eq!(lab.view().scrolled_rows, 0, "case={case}");
    }
}

#[test]
fn tv_12_a_trimmed_position_moves_to_the_oldest_row() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.key(KeyName::Home, SHIFT);
    lab.answer();
    assert_eq!(lab.view().lines[0], "l0");
    lab.out("\r\nx".repeat(10_000).as_str());
    lab.answer();
    let view = lab.view();
    assert_eq!(view.scrolled_rows, 10_000);
    assert_eq!(view.lines[0], "l16");
}

#[test]
fn tv_15_tv_16_tv_17_rows_are_blank_until_their_page_arrives() {
    let mut lab = Lab::numbered(20, 4, 300);
    assert!(lab.query.is_none(), "live output queries nothing");
    lab.wheel_3(MouseButton::WheelUp);
    assert_eq!(lab.view().lines, ["", "", "", "l296"]);
    lab.wheel_3(MouseButton::WheelUp);
    assert_eq!(lab.answer(), 1, "one page covers a viewport above");
    assert_eq!(lab.view().lines, ["l290", "l291", "l292", "l293"]);
    for _ in 0..19 {
        lab.wheel_3(MouseButton::WheelUp);
        lab.answer();
    }
    assert_eq!(lab.view().lines[0], "l233", "the next older page was asked");
}

#[test]
fn tv_19_a_bad_epoch_clears_the_cache_and_returns_to_live() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel(MouseButton::WheelUp);
    let query = lab.query.take().expect("page wanted");
    lab.runner.output(1, 1, b"\x1b[3J").expect("output");
    let response = lab.runner.query(query.method(), query.payload());
    let outputs = lab
        .viewer
        .query_result(query.method(), Some(&response.expect("answered")));
    assert!(outputs.query.is_none());
    assert_eq!(lab.view().scrolled_rows, 0);
}

#[test]
fn a_failed_or_refused_query_is_not_retried_until_new_input() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.wheel(MouseButton::WheelUp);
    let query = lab.query.take().expect("page wanted");
    let outputs = lab.viewer.query_result(query.method(), None);
    assert!(outputs.query.is_none(), "case=failed");
    lab.wheel(MouseButton::WheelUp);
    assert!(lab.query.take().is_some(), "case=asked-again");
    lab.viewer.query_refused();
    lab.key(KeyName::PageUp, SHIFT);
    assert!(lab.query.is_some(), "case=after-refusal");
    assert!(lab.key(KeyName::Escape, NONE).len() == 1);
}
