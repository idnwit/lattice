use gpui::MouseButton as GpuiMouseButton;
use lattice_input_events::{KeyName, MouseAction, MouseButton};

use super::*;
use crate::view::chord_config::{ChordFallbackConfig, ChordFallbackError, FallbackModifiers};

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

/// [`chrome_chord`] with no extra keyboard state.
fn chord(
    keystroke: &Keystroke,
    macos: bool,
    fallback: &ChordFallbackConfig,
) -> Option<ChromeChord> {
    chrome_chord(keystroke, macos, fallback, HeldKeys::default())
}

/// [`map_terminal_keystroke`] with no extra keyboard state.
fn map_key(
    keystroke: &Keystroke,
    macos: bool,
    fallback: &ChordFallbackConfig,
) -> TerminalKeyAction {
    map_terminal_keystroke(keystroke, macos, fallback, HeldKeys::default())
}

fn mapped(key: &str, key_char: Option<&str>) -> Option<InputEvent> {
    match map_key(
        &stroke(key, key_char, modifiers(false, false, false, false)),
        false,
        &ChordFallbackConfig::default(),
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

fn map_default(
    key: &str,
    key_char: Option<&str>,
    mods: Modifiers,
    macos: bool,
) -> TerminalKeyAction {
    map_key(
        &stroke(key, key_char, mods),
        macos,
        &ChordFallbackConfig::default(),
    )
}

#[test]
fn modifiers_map_independently_and_super_stays_off_ordinary_keys() {
    assert_eq!(
        map_default("c", None, modifiers(false, true, false, false), false),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character("c".to_owned()),
            shift: false,
            ctrl: true,
            alt: false,
            meta: false,
        })
    );
    assert_eq!(
        map_default("left", None, modifiers(true, false, true, false), false),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::ArrowLeft,
            shift: true,
            ctrl: false,
            alt: true,
            meta: false,
        })
    );
    assert_eq!(
        map_default("a", Some("a"), modifiers(false, false, false, true), true),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character("a".to_owned()),
            shift: false,
            ctrl: false,
            alt: false,
            meta: true,
        })
    );
    assert_eq!(
        map_default("left", None, modifiers(true, true, false, false), false),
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
    let fallback = ChordFallbackConfig::default();
    let mut cases = vec![
        ("k", false, true),
        ("1", false, true),
        ("b", false, true),
        (",", false, true),
        ("t", false, true),
        ("t", true, true),
        ("d", false, true),
        ("d", true, true),
        ("w", false, true),
        ("w", true, true),
        ("enter", true, true),
        ("enter", false, false),
        ("a", false, false),
        ("k", true, false),
    ];
    cases.push(("left", false, false));
    for (key, shift, consumed) in cases {
        let stroke = stroke(key, None, modifiers(shift, false, false, true));
        let got = map_key(&stroke, true, &fallback) == TerminalKeyAction::ChromeConsumed;
        assert_eq!(got, consumed, "case=cmd-{key} shift={shift}");
    }
    let alt_left = stroke("left", None, modifiers(false, false, true, false));
    assert_eq!(
        map_key(&alt_left, false, &fallback),
        TerminalKeyAction::ChromeConsumed
    );
    let ctrl_shift_d = stroke("d", None, modifiers(true, true, false, false));
    assert_eq!(
        map_key(&ctrl_shift_d, false, &fallback),
        TerminalKeyAction::ChromeConsumed
    );
    assert!(matches!(
        map_key(&ctrl_shift_d, true, &fallback),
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
    let fallback = ChordFallbackConfig::default();
    let cmd_v = stroke("v", None, modifiers(false, false, false, true));
    assert_eq!(map_key(&cmd_v, true, &fallback), TerminalKeyAction::Paste);
    assert_eq!(map_key(&cmd_v, false, &fallback), TerminalKeyAction::Paste);
    let ctrl_v = stroke("v", None, modifiers(false, true, false, false));
    assert!(matches!(
        map_key(&ctrl_v, false, &fallback),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            ..
        })
    ));
    let ctrl_shift_v = stroke("v", None, modifiers(true, true, false, false));
    assert_eq!(
        map_key(&ctrl_shift_v, false, &fallback),
        TerminalKeyAction::Paste
    );
    assert!(matches!(
        map_key(&ctrl_shift_v, true, &fallback),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            shift: true,
            ..
        })
    ));
    let ctrl_alt_shift_v = stroke("v", None, modifiers(true, true, true, false));
    assert!(matches!(
        map_key(&ctrl_alt_shift_v, false, &fallback),
        TerminalKeyAction::Key(InputEvent::Key {
            name: KeyName::Character(_),
            ctrl: true,
            alt: true,
            shift: true,
            ..
        })
    ));
}

#[test]
fn fallback_config_validates_against_bare_ctrl_single_modifiers_and_tier_collisions() {
    assert_eq!(
        FallbackModifiers::try_new(false, false, false),
        Err(ChordFallbackError::EmptyModifiers)
    );
    assert_eq!(
        FallbackModifiers::try_new(true, false, false),
        Err(ChordFallbackError::BareControlForbidden)
    );
    assert_eq!(
        FallbackModifiers::try_new(false, true, false),
        Err(ChordFallbackError::SingleModifierForbidden)
    );
    assert_eq!(
        FallbackModifiers::try_new(false, false, true),
        Err(ChordFallbackError::SingleModifierForbidden)
    );
    assert_eq!(
        ChordFallbackConfig::try_new(FallbackModifiers::CTRL_SHIFT, FallbackModifiers::CTRL_SHIFT),
        Err(ChordFallbackError::CollidingTiers)
    );
    assert_eq!(
        ChordFallbackConfig::default().with_shifted(FallbackModifiers::CTRL_SHIFT),
        Err(ChordFallbackError::CollidingTiers)
    );
    assert_eq!(
        ChordFallbackConfig::default().with_unmodified(FallbackModifiers::CTRL_ALT_SHIFT),
        Err(ChordFallbackError::CollidingTiers)
    );
    assert_eq!(
        ChordFallbackError::EmptyModifiers.code(),
        "chord_fallback.empty_modifiers"
    );
    assert_eq!(
        ChordFallbackError::BareControlForbidden.code(),
        "chord_fallback.bare_control_forbidden"
    );
    assert_eq!(
        ChordFallbackError::SingleModifierForbidden.code(),
        "chord_fallback.single_modifier_forbidden"
    );
    assert_eq!(
        ChordFallbackError::CollidingTiers.code(),
        "chord_fallback.colliding_tiers"
    );
    let defaults = ChordFallbackConfig::default();
    assert_eq!(defaults.unmodified().label(), "Ctrl+Shift");
    assert_eq!(defaults.shifted().label(), "Ctrl+Alt+Shift");
    assert!(defaults.unmodified().ctrl());
    assert!(!defaults.unmodified().alt());
    assert!(defaults.unmodified().shift());
    assert!(defaults.shifted().alt());
}

#[test]
fn default_fallback_chords_are_collision_free_for_unmodified_and_shifted_keys() {
    let fallback = ChordFallbackConfig::default();
    let ctrl_shift = modifiers(true, true, false, false);
    let ctrl_alt_shift = modifiers(true, true, true, false);

    let unmodified_cases = [
        ("k", Some(ChromeChord::CommandPalette)),
        ("1", Some(ChromeChord::SelectWorkerSlot(0))),
        ("9", Some(ChromeChord::SelectWorkerSlot(8))),
        ("b", Some(ChromeChord::ToggleSidebar)),
        (",", Some(ChromeChord::Settings)),
        ("t", Some(ChromeChord::NewTab)),
        ("d", Some(ChromeChord::SplitRight)),
        ("w", Some(ChromeChord::ClosePane)),
        ("enter", None),
    ];
    for (key, want) in unmodified_cases {
        assert_eq!(
            chord(&stroke(key, None, ctrl_shift), false, &fallback),
            want,
            "case=ctrl-shift-{key}"
        );
    }

    let shifted_cases = [
        ("t", Some(ChromeChord::NewSession)),
        ("d", Some(ChromeChord::SplitDown)),
        ("w", Some(ChromeChord::ForceKillTab)),
        ("enter", Some(ChromeChord::ZoomPane)),
        ("k", None),
        ("b", None),
        ("1", None),
    ];
    for (key, want) in shifted_cases {
        assert_eq!(
            chord(&stroke(key, None, ctrl_alt_shift), false, &fallback),
            want,
            "case=ctrl-alt-shift-{key}"
        );
    }

    for key in ["c", "d", "t", "w", "z", "v"] {
        assert_eq!(
            chord(
                &stroke(key, None, modifiers(false, true, false, false)),
                false,
                &fallback
            ),
            None,
            "case=bare-ctrl-{key}-passes-in20"
        );
    }
    assert_eq!(
        chord(&stroke("w", None, ctrl_shift), true, &fallback),
        None,
        "case=macos-ignores-ctrl-shift-fallback"
    );
    assert_eq!(
        chord(&stroke("w", None, ctrl_alt_shift), true, &fallback),
        None,
        "case=macos-ignores-ctrl-alt-shift-fallback"
    );
}

#[test]
fn custom_fallback_config_overrides_default_chords() {
    let custom =
        ChordFallbackConfig::try_new(FallbackModifiers::CTRL_ALT, FallbackModifiers::ALT_SHIFT)
            .expect("distinct two-modifier tiers");
    let ctrl_alt = modifiers(false, true, true, false);
    let alt_shift = modifiers(true, false, true, false);
    let default_unmod = modifiers(true, true, false, false);
    let default_shifted = modifiers(true, true, true, false);

    assert_eq!(
        chord(&stroke("w", None, ctrl_alt), false, &custom),
        Some(ChromeChord::ClosePane)
    );
    assert_eq!(
        chord(&stroke("t", None, ctrl_alt), false, &custom),
        Some(ChromeChord::NewTab)
    );
    assert_eq!(
        chord(&stroke("d", None, ctrl_alt), false, &custom),
        Some(ChromeChord::SplitRight)
    );
    assert_eq!(
        chord(&stroke("w", None, alt_shift), false, &custom),
        Some(ChromeChord::ForceKillTab)
    );
    assert_eq!(
        chord(&stroke("t", None, alt_shift), false, &custom),
        Some(ChromeChord::NewSession)
    );
    assert_eq!(
        chord(&stroke("d", None, alt_shift), false, &custom),
        Some(ChromeChord::SplitDown)
    );
    assert_eq!(
        chord(&stroke("enter", None, alt_shift), false, &custom),
        Some(ChromeChord::ZoomPane)
    );
    assert_eq!(
        chord(&stroke("w", None, default_unmod), false, &custom),
        None
    );
    assert_eq!(
        chord(&stroke("w", None, default_shifted), false, &custom),
        None
    );
    assert_eq!(
        chord(
            &stroke("left", None, modifiers(false, false, true, false)),
            false,
            &custom
        ),
        Some(ChromeChord::FocusPrevPane)
    );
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

/// Shift held on a layout with US symbols.
const SHIFT_US: HeldKeys = HeldKeys {
    shift: true,
    us_symbols: true,
};

#[test]
fn shifted_symbol_keys_match_their_fallback_chords_in_3() {
    // Linux reports Shift+`,` and Shift+digit as the shifted symbol with the
    // Shift modifier cleared.
    let fallback = ChordFallbackConfig::default();
    let ctrl = modifiers(false, true, false, false);
    for (key, want) in [
        ("<", ChromeChord::Settings),
        ("!", ChromeChord::SelectWorkerSlot(0)),
        ("@", ChromeChord::SelectWorkerSlot(1)),
        ("^", ChromeChord::SelectWorkerSlot(5)),
        ("(", ChromeChord::SelectWorkerSlot(8)),
    ] {
        let symbol = stroke(key, None, ctrl);
        let got = chrome_chord(&symbol, false, &fallback, SHIFT_US);
        assert_eq!(got, Some(want), "case={key}");
        let got = chrome_chord(&symbol, true, &fallback, SHIFT_US);
        assert_eq!(got, None, "case={key} mac");
        let got = chrome_chord(&symbol, false, &fallback, HeldKeys::default());
        assert_eq!(got, None, "case={key} no Shift held (IN-20)");
    }
}

#[test]
fn symbols_of_a_non_us_layout_select_no_slot() {
    // German Shift+8 is `(`, which a US keyboard types with 9.
    let held = HeldKeys {
        shift: true,
        us_symbols: false,
    };
    let fallback = ChordFallbackConfig::default();
    let ctrl = modifiers(false, true, false, false);
    let got = chrome_chord(&stroke("(", None, ctrl), false, &fallback, held);
    assert_eq!(got, None, "case=symbol");
    let got = chrome_chord(&stroke("8", None, ctrl), false, &fallback, held);
    assert_eq!(got, Some(ChromeChord::SelectWorkerSlot(7)), "case=digit");
}

#[test]
fn us_symbol_layouts_are_recognized_by_xkb_name() {
    for (name, want) in [
        ("English (US)", true),
        ("English (US, intl., with dead keys)", true),
        ("English (Dvorak)", true),
        ("English (Colemak)", true),
        ("Vietnamese (US)", true),
        ("English (UK)", false),
        ("English (programmer Dvorak)", false),
        ("German", false),
        ("French", false),
        ("Vietnamese", false),
        ("unknown", false),
    ] {
        assert_eq!(has_us_symbols(name), want, "case={name}");
    }
}
