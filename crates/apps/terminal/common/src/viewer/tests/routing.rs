//! The pointer and wheel routing table.

use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_view_tree::CellRange;

use super::lab::Lab;
use crate::{TermKeyRequest, TermMouseRequest};

const MOUSE: &str = "\x1b[?1000h";
const ALTERNATE: &str = "\x1b[?1049h";

fn methods(actions: &[crate::ViewerAction]) -> Vec<&'static str> {
    actions.iter().map(|action| action.method()).collect()
}

#[test]
fn the_wheel_follows_the_first_matching_row() {
    use MouseButton::{WheelLeft, WheelUp};
    let both = format!("{ALTERNATE}{MOUSE}");
    let cases = [
        ("main", "", false, WheelUp, None, 1),
        ("main-shift", "", true, WheelLeft, None, 1),
        ("alternate", ALTERNATE, false, WheelUp, Some("key"), 0),
        ("alternate-shift", ALTERNATE, true, WheelLeft, None, 0),
        ("mouse-mode", MOUSE, false, WheelUp, Some("mouse"), 0),
        ("mouse-mode-shift", MOUSE, true, WheelLeft, None, 1),
        (
            "alternate-mouse",
            both.as_str(),
            false,
            WheelUp,
            Some("mouse"),
            0,
        ),
    ];
    for (case, setup, shift, button, intent, scrolled) in cases {
        let mut lab = Lab::numbered(20, 4, 20);
        lab.out(setup);
        let actions = lab.mouse(MouseAction::Wheel, button, (0, 0), shift);
        assert_eq!(methods(&actions), Vec::from_iter(intent), "case={case}");
        assert_eq!(lab.view().scrolled_rows, scrolled, "case={case}");
    }
}

#[test]
fn the_alternate_screen_wheel_sends_one_arrow_key_per_event() {
    let mut lab = Lab::numbered(20, 4, 20);
    lab.out(ALTERNATE);
    let actions = lab.wheel_3(MouseButton::WheelDown);
    assert_eq!(methods(&actions), ["key", "key", "key"]);
    let request = TermKeyRequest::decode(actions[0].payload()).expect("key");
    assert_eq!(request.name(), &KeyName::ArrowDown);
}

#[test]
fn drags_select_locally_unless_the_program_owns_the_mouse() {
    let cases = [
        ("main", "", false, 0, true),
        ("alternate", ALTERNATE, false, 0, true),
        ("mouse-mode", MOUSE, false, 3, false),
        ("mouse-mode-shift", MOUSE, true, 0, true),
    ];
    for (case, setup, shift, intents, selected) in cases {
        let mut lab = Lab::new(20, 4);
        lab.out(setup);
        lab.out("hello world");
        let left = MouseButton::Left;
        let mut sent = lab.mouse(MouseAction::Press, left, (0, 0), shift);
        sent.extend(lab.mouse(MouseAction::Motion, left, (4, 0), shift));
        sent.extend(lab.mouse(MouseAction::Release, left, (4, 0), shift));
        assert_eq!(sent.len(), intents, "case={case}");
        assert_eq!(lab.view().selection.is_some(), selected, "case={case}");
    }
}

#[test]
fn other_buttons_and_hover_reach_only_a_program_that_asked() {
    for (case, setup, intents) in [("off", "", 0), ("on", "\x1b[?1003h", 1)] {
        let mut lab = Lab::new(20, 4);
        lab.out(setup);
        let hover = lab.mouse(MouseAction::Motion, MouseButton::None, (2, 1), false);
        let right = lab.mouse(MouseAction::Press, MouseButton::Right, (1, 1), false);
        assert_eq!(
            (right.len(), hover.len()),
            (intents, intents),
            "case={case}"
        );
        let shifted = lab.mouse(MouseAction::Press, MouseButton::Right, (1, 1), true);
        assert!(shifted.is_empty(), "case={case}");
    }
}

#[test]
fn tv_27_only_meta_c_is_the_copy_request() {
    let c = || KeyName::Character("c".to_owned());
    for (case, mods, delivered) in [
        ("meta", [false, false, false, true], 0),
        ("ctrl", [false, true, false, false], 1),
        ("ctrl-shift", [true, true, false, false], 1),
        ("meta-shift", [true, false, false, true], 1),
        ("plain", [false; 4], 1),
    ] {
        let mut lab = Lab::new(20, 4);
        assert_eq!(lab.key(c(), mods).len(), delivered, "case={case}");
    }
}

fn sent(actions: &[crate::ViewerAction]) -> Vec<(MouseAction, MouseButton, u32)> {
    actions
        .iter()
        .map(|action| {
            let request = TermMouseRequest::decode(action.payload()).expect("mouse");
            (request.action(), request.button(), request.col())
        })
        .collect()
}

#[test]
fn tv_59_a_motion_with_no_button_ends_the_drag_and_keeps_the_selection() {
    let mut lab = Lab::numbered(20, 4, 20);
    let left = MouseButton::Left;
    lab.mouse(MouseAction::Press, left, (1, 0), false);
    lab.mouse(MouseAction::Motion, left, (4, 0), false);
    let kept = lab.view().selection;
    assert!(kept.is_some());
    lab.mouse(MouseAction::Motion, MouseButton::None, (11, 2), false);
    assert_eq!(lab.view().selection, kept, "case=hover");
    lab.mouse(MouseAction::Motion, MouseButton::None, (12, 3), false);
    assert_eq!(lab.view().selection, kept, "case=second-hover");
    lab.wheel_3(MouseButton::WheelUp);
    // The wheel only scrolls: the same cells are shown three rows lower.
    let lower = kept.map(|range| CellRange {
        start_row: range.start_row + 3,
        end_row: range.end_row + 3,
        ..range
    });
    assert_eq!(lab.view().selection, lower, "case=plain-wheel");
    let late = lab.mouse(MouseAction::Release, left, (12, 3), false);
    assert!(late.is_empty(), "case=late-release");
    assert_eq!(lab.view().selection, lower, "case=late-release");
}

#[test]
fn tv_60_tv_62_a_lost_release_is_sent_once() {
    for button in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
        let mut lab = Lab::new(20, 4);
        lab.out("\x1b[?1003h");
        lab.mouse(MouseAction::Press, button, (1, 1), false);
        let hover = lab.mouse(MouseAction::Motion, MouseButton::None, (5, 1), false);
        assert_eq!(
            sent(&hover),
            [
                (MouseAction::Release, button, 5),
                (MouseAction::Motion, MouseButton::None, 5)
            ],
        );
        let late = lab.mouse(MouseAction::Release, button, (5, 1), false);
        assert_eq!(sent(&late), [], "case=late");
        let again = lab.mouse(MouseAction::Motion, MouseButton::None, (6, 1), false);
        assert_eq!(sent(&again).len(), 1, "case=again");
    }
}

#[test]
fn tv_61_tv_62_releases_pair_with_the_presses_the_program_got() {
    let left = MouseButton::Left;
    let mut lab = Lab::new(20, 4);
    lab.out(MOUSE);
    lab.mouse(MouseAction::Press, left, (1, 1), false);
    let shifted = lab.mouse(MouseAction::Release, left, (2, 1), true);
    assert_eq!(sent(&shifted), [(MouseAction::Release, left, 2)]);
    let second = lab.mouse(MouseAction::Release, left, (2, 1), false);
    assert_eq!(sent(&second), [], "case=second");
    lab.mouse(MouseAction::Press, left, (1, 1), true);
    let local = lab.mouse(MouseAction::Release, left, (4, 1), false);
    assert_eq!(sent(&local), [], "case=local-drag");
}
