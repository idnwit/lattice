use gpui::MouseButton as GpuiMouseButton;
use lattice_input_events::{KeyName, MouseAction, MouseButton};

use super::*;

fn modifiers(shift: bool, control: bool, alt: bool, platform: bool) -> Modifiers {
    Modifiers {
        shift,
        control,
        alt,
        platform,
        function: false,
    }
}

fn stroke(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.to_owned(),
        key_char: key_char.map(str::to_owned),
    }
}

fn mapped(key: &str, key_char: Option<&str>) -> Option<InputEvent> {
    match map_terminal_keystroke(
        &stroke(key, key_char, modifiers(false, false, false, false)),
        false,
    ) {
        TerminalKeyAction::Key(event) => Some(event),
        _ => None,
    }
}

fn plain_key(name: KeyName) -> InputEvent {
    InputEvent::Key {
        name,
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    }
}

#[test]
fn named_keys_map_to_v0_and_v1_key_names() {
    let cases = [
        ("enter", KeyName::Enter),
        ("escape", KeyName::Escape),
        ("tab", KeyName::Tab),
        ("backspace", KeyName::Backspace),
        ("delete", KeyName::Delete),
        ("up", KeyName::ArrowUp),
        ("down", KeyName::ArrowDown),
        ("left", KeyName::ArrowLeft),
        ("right", KeyName::ArrowRight),
        ("home", KeyName::Home),
        ("end", KeyName::End),
        ("pageup", KeyName::PageUp),
        ("pagedown", KeyName::PageDown),
        ("f1", KeyName::F1),
        ("f2", KeyName::F2),
        ("f3", KeyName::F3),
        ("f4", KeyName::F4),
        ("f5", KeyName::F5),
        ("f6", KeyName::F6),
        ("f7", KeyName::F7),
        ("f8", KeyName::F8),
        ("f9", KeyName::F9),
        ("f10", KeyName::F10),
        ("f11", KeyName::F11),
        ("f12", KeyName::F12),
    ];
    for (source, name) in cases {
        assert_eq!(
            mapped(source, None),
            Some(plain_key(name.clone())),
            "case={source}"
        );
    }
    for alias in ["arrow_up", "arrowup", "page_up", "page_down", "return"] {
        assert!(mapped(alias, None).is_some(), "case={alias}");
    }
}

#[test]
fn characters_include_unicode_scalars_and_space() {
    assert_eq!(
        mapped("a", Some("a")),
        Some(plain_key(KeyName::Character("a".to_owned())))
    );
    assert_eq!(
        mapped("a", Some("A")),
        Some(plain_key(KeyName::Character("A".to_owned())))
    );
    assert_eq!(
        mapped("space", Some(" ")),
        Some(plain_key(KeyName::Character(" ".to_owned())))
    );
    assert_eq!(
        mapped("é", Some("é")),
        Some(plain_key(KeyName::Character("é".to_owned())))
    );
    assert_eq!(
        mapped("c", None),
        Some(plain_key(KeyName::Character("c".to_owned())))
    );
    assert_eq!(mapped("shift", None), None);
    assert_eq!(mapped("f13", None), None);
    assert_eq!(
        mapped("x", Some("xy")),
        Some(plain_key(KeyName::Character("x".to_owned())))
    );
}

#[test]
fn modifiers_map_independently_and_super_stays_off_ordinary_keys() {
    let ctrl_c = map_terminal_keystroke(
        &stroke("c", None, modifiers(false, true, false, false)),
        false,
    );
    assert_eq!(
        ctrl_c,
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character("c".to_owned()),
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
        })
    );
    let alt_shift_left = map_terminal_keystroke(
        &stroke("left", None, modifiers(true, false, true, false)),
        false,
    );
    assert_eq!(
        alt_shift_left,
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::ArrowLeft,
            shift: true,
            ctrl: false,
            alt: true,
            meta: false,
        })
    );
    let cmd_a = map_terminal_keystroke(
        &stroke("a", Some("a"), modifiers(false, false, false, true)),
        true,
    );
    assert_eq!(
        cmd_a,
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character("a".to_owned()),
            shift: false,
            ctrl: false,
            alt: false,
            meta: true,
        })
    );
    let ctrl_shift_left = map_terminal_keystroke(
        &stroke("left", None, modifiers(true, true, false, false)),
        false,
    );
    assert_eq!(
        ctrl_shift_left,
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::ArrowLeft,
            shift: true,
            ctrl: true,
            alt: false,
            meta: false,
        })
    );
}

#[test]
fn finite_chrome_chord_map_is_consumed_per_platform() {
    let mut cases = vec![
        ("k", false, true),
        ("1", false, true),
        ("b", false, true),
        (",", false, true),
        ("t", false, true),
        ("d", false, true),
        ("d", true, true),
        ("w", false, true),
        ("w", true, true),
        ("enter", true, true),
        ("a", false, false),
        ("k", true, false),
    ];
    cases.push(("left", false, false));
    for (key, shift, consumed) in cases {
        let stroke = stroke(key, None, modifiers(shift, false, false, true));
        let got = map_terminal_keystroke(&stroke, true) == TerminalKeyAction::ChromeConsumed;
        assert_eq!(got, consumed, "case=cmd-{key} shift={shift}");
    }
    let alt_left = stroke("left", None, modifiers(false, false, true, false));
    assert_eq!(
        map_terminal_keystroke(&alt_left, false),
        TerminalKeyAction::ChromeConsumed
    );
    let ctrl_shift_d = stroke("d", None, modifiers(true, true, false, false));
    assert_eq!(
        map_terminal_keystroke(&ctrl_shift_d, false),
        TerminalKeyAction::ChromeConsumed
    );
    assert!(matches!(
        map_terminal_keystroke(&ctrl_shift_d, true),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            shift: true,
            ..
        })
    ));
}

#[test]
fn paste_chord_is_platform_specific_and_bare_ctrl_v_passes() {
    let cmd_v = stroke("v", None, modifiers(false, false, false, true));
    assert_eq!(
        map_terminal_keystroke(&cmd_v, true),
        TerminalKeyAction::Paste
    );
    assert_eq!(
        map_terminal_keystroke(&cmd_v, false),
        TerminalKeyAction::Paste
    );
    let ctrl_v = stroke("v", None, modifiers(false, true, false, false));
    assert!(matches!(
        map_terminal_keystroke(&ctrl_v, false),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            ..
        })
    ));
    let ctrl_shift_v = stroke("v", None, modifiers(true, true, false, false));
    assert_eq!(
        map_terminal_keystroke(&ctrl_shift_v, false),
        TerminalKeyAction::Paste
    );
    assert!(matches!(
        map_terminal_keystroke(&ctrl_shift_v, true),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            shift: true,
            ..
        })
    ));
}

#[test]
fn pointer_positions_map_to_zero_based_cells_inside_the_grid() {
    let grid = CellGrid {
        origin_x: 10.0,
        origin_y: 20.0,
        cell_w: 7.8,
        cell_h: 20.0,
        cols: 4,
        rows: 3,
    };
    let cases = [
        ((10.0, 20.0), Some((0, 0))),
        ((17.9, 39.9), Some((1, 0))),
        ((25.6, 60.0), Some((2, 2))),
        ((9.9, 20.0), None),
        ((10.0, 19.9), None),
        ((41.2, 20.0), None),
        ((10.0, 80.0), None),
        ((f32::NAN, 20.0), None),
    ];
    for ((x, y), want) in cases {
        assert_eq!(cell_at(x, y, &grid), want, "case={x},{y}");
    }
    let empty = CellGrid { cols: 0, ..grid };
    assert_eq!(cell_at(10.0, 20.0, &empty), None);
    let flat = CellGrid {
        cell_w: 0.0,
        ..grid
    };
    assert_eq!(cell_at(10.0, 20.0, &flat), None);
}

#[test]
fn mouse_buttons_and_modifiers_map_to_v1_fields() {
    assert_eq!(
        map_mouse_button(GpuiMouseButton::Left),
        Some(MouseButton::Left)
    );
    assert_eq!(
        map_mouse_button(GpuiMouseButton::Right),
        Some(MouseButton::Right)
    );
    assert_eq!(
        map_mouse_button(GpuiMouseButton::Middle),
        Some(MouseButton::Middle)
    );
    let event = mouse_event(
        MouseAction::Press,
        MouseButton::Left,
        3,
        4,
        &modifiers(true, true, true, false),
    );
    assert_eq!(
        event,
        InputEvent::Mouse {
            action: MouseAction::Press,
            button: MouseButton::Left,
            col: 3,
            row: 4,
            shift: true,
            ctrl: true,
            alt: true,
            meta: false,
        }
    );
}

#[test]
fn wheel_deltas_pick_the_dominant_axis_and_sign() {
    assert_eq!(wheel_button(0.0, 1.0), Some(MouseButton::WheelUp));
    assert_eq!(wheel_button(0.0, -1.0), Some(MouseButton::WheelDown));
    assert_eq!(wheel_button(1.0, 0.0), Some(MouseButton::WheelLeft));
    assert_eq!(wheel_button(-1.0, 0.0), Some(MouseButton::WheelRight));
    assert_eq!(wheel_button(0.0, 0.0), None);
    assert_eq!(wheel_button(f32::NAN, 1.0), None);
}
