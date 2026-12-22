use gpui::MouseButton as GpuiMouseButton;
use lattice_input_events::{KeyName, MouseAction, MouseButton};

use super::*;
use crate::shortcuts::{Action, Chord, OptionKey, Platform, Resolved, Shortcuts};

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

/// [`map_terminal_keystroke`] with default bindings and no held keys.
fn map_key(keystroke: &Keystroke, macos: bool) -> TerminalKeyAction {
    map_with(keystroke, macos, &Shortcuts::default())
}

fn map_with(keystroke: &Keystroke, macos: bool, shortcuts: &Shortcuts) -> TerminalKeyAction {
    map_terminal_keystroke(keystroke, macos, shortcuts, HeldKeys::default())
}

fn mapped(key: &str, key_char: Option<&str>) -> Option<InputEvent> {
    match map_key(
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

fn map_default(
    key: &str,
    key_char: Option<&str>,
    mods: Modifiers,
    macos: bool,
) -> TerminalKeyAction {
    map_key(&stroke(key, key_char, mods), macos)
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

fn key_event(name: KeyName, shift: bool, ctrl: bool, alt: bool, meta: bool) -> TerminalKeyAction {
    TerminalKeyAction::Key(InputEvent::Key {
        name,
        shift,
        ctrl,
        alt,
        meta,
    })
}

fn character(text: &str) -> KeyName {
    KeyName::Character(text.to_owned())
}

/// `ctrl+shift+t` as a keystroke.
fn pressed(text: &str) -> Keystroke {
    let mut parts: Vec<&str> = text.split('+').collect();
    let key = parts.pop().expect("a key");
    let has = |name| parts.contains(&name);
    let mods = modifiers(has("shift"), has("ctrl"), has("alt"), has("super"));
    stroke(key, None, mods)
}

/// Default bindings with stored changes, on Linux.
fn bound(entries: &[(&str, &str)]) -> Shortcuts {
    let entries: Vec<(String, String)> = entries
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    let (shortcuts, rejected) = Shortcuts::load(&entries, Platform::Other);
    assert!(rejected.is_empty(), "{rejected:?}");
    shortcuts
}

#[test]
fn deck_chords_never_reach_the_terminal_in_9() {
    for text in [
        "super+k",
        "super+w",
        "super+shift+t",
        "ctrl+shift+t",
        "ctrl+shift+b",
        "ctrl+alt+shift+w",
        "alt+left",
    ] {
        let got = map_key(&pressed(text), false);
        assert_eq!(got, TerminalKeyAction::ChromeConsumed, "case={text}");
    }
    // The Linux forms of unbuilt chords stay with the deck (SC-25).
    for text in [
        "ctrl+shift+k",
        "ctrl+shift+d",
        "ctrl+shift+w",
        "ctrl+alt+shift+d",
        "ctrl+alt+shift+t",
        "ctrl+alt+shift+enter",
    ] {
        let got = map_key(&pressed(text), false);
        assert_eq!(got, TerminalKeyAction::ChromeConsumed, "case={text}");
        let got = map_key(&pressed(text), true);
        assert!(matches!(got, TerminalKeyAction::Key(_)), "case={text} mac");
    }
    let taken = bound(&[("copy", "ctrl+shift+d")]);
    let got = map_with(&pressed("ctrl+shift+d"), false, &taken);
    assert!(matches!(
        got,
        TerminalKeyAction::Key(InputEvent::Key { meta: true, .. })
    ));
    for text in ["ctrl+b", "ctrl+shift+enter"] {
        let got = map_key(&pressed(text), false);
        assert!(matches!(got, TerminalKeyAction::Key(_)), "case={text}");
    }
}

#[test]
fn the_copy_chord_becomes_meta_c_sc_14() {
    let want = key_event(character("c"), false, false, false, true);
    assert_eq!(map_key(&pressed("ctrl+shift+c"), false), want, "case=linux");
    assert_eq!(map_key(&pressed("super+c"), false), want, "case=super");
    assert_eq!(map_key(&pressed("super+c"), true), want, "case=mac");
    let rebound = bound(&[("copy", "f5")]);
    assert_eq!(
        map_with(&pressed("f5"), false, &rebound),
        want,
        "case=rebound"
    );
}

#[test]
fn scroll_chords_become_the_default_scroll_keys_sc_15() {
    let shortcuts = bound(&[
        ("scroll_page_up", "f5"),
        ("scroll_page_down", "f6"),
        ("scroll_top", "f7"),
        ("scroll_bottom", "f8"),
    ]);
    let cases = [
        ("f5", KeyName::PageUp),
        ("f6", KeyName::PageDown),
        ("f7", KeyName::Home),
        ("f8", KeyName::End),
    ];
    for (text, name) in cases {
        let want = key_event(name, true, false, false, false);
        assert_eq!(
            map_with(&pressed(text), false, &shortcuts),
            want,
            "case={text}"
        );
    }
    let got = map_key(&pressed("shift+pageup"), false);
    assert_eq!(got, key_event(KeyName::PageUp, true, false, false, false));
}

#[test]
fn the_default_of_a_rebound_terminal_action_does_nothing_sc_16() {
    let shortcuts = bound(&[("copy", "f5"), ("paste", "f6"), ("scroll_top", "f7")]);
    for text in [
        "ctrl+shift+c",
        "super+c",
        "ctrl+shift+v",
        "super+v",
        "shift+home",
    ] {
        let got = map_with(&pressed(text), false, &shortcuts);
        assert_eq!(got, TerminalKeyAction::ChromeConsumed, "case={text}");
    }
    assert_eq!(
        map_with(&pressed("f6"), false, &shortcuts),
        TerminalKeyAction::Paste
    );
}

#[test]
fn paste_chord_is_platform_specific_and_bare_ctrl_v_passes() {
    assert_eq!(map_key(&pressed("super+v"), true), TerminalKeyAction::Paste);
    assert_eq!(
        map_key(&pressed("super+v"), false),
        TerminalKeyAction::Paste
    );
    assert_eq!(
        map_key(&pressed("ctrl+shift+v"), false),
        TerminalKeyAction::Paste
    );
    for (text, macos) in [
        ("ctrl+v", false),
        ("ctrl+shift+v", true),
        ("ctrl+alt+shift+v", false),
    ] {
        let got = map_key(&pressed(text), macos);
        assert!(matches!(got, TerminalKeyAction::Key(_)), "case={text}");
    }
}

/// Option+B as macOS reports it.
fn option_b(shift: bool) -> Keystroke {
    let composed = if shift { "ı" } else { "∫" };
    stroke("b", Some(composed), modifiers(shift, false, true, false))
}

#[test]
fn option_works_as_alt_by_default_on_macos_sc_18() {
    let got = map_key(&option_b(false), true);
    assert_eq!(got, key_event(character("b"), false, false, true, false));
    let got = map_key(&option_b(true), true);
    assert_eq!(got, key_event(character("B"), true, false, true, false));
    let enter = stroke("enter", None, modifiers(false, false, true, false));
    let got = map_key(&enter, true);
    assert_eq!(got, key_event(KeyName::Enter, false, false, true, false));
}

#[test]
fn option_as_text_sends_the_composed_character_sc_18() {
    let mut shortcuts = Shortcuts::default();
    shortcuts.set_option_key(OptionKey::Text);
    let got = map_with(&option_b(false), true, &shortcuts);
    assert_eq!(got, key_event(character("∫"), false, false, false, false));
    // Elsewhere Alt stays Alt.
    let got = map_with(&option_b(false), false, &shortcuts);
    assert_eq!(got, key_event(character("∫"), false, false, true, false));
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

fn resolve(keystroke: &Keystroke, macos: bool, held: HeldKeys) -> Option<Resolved> {
    let platform = Platform::from_mac(macos);
    chord_of(keystroke, held).and_then(|chord| Shortcuts::default().resolve(chord, platform))
}

#[test]
fn shifted_symbol_keys_match_their_chords_in_3() {
    // Linux reports Shift+`,` and Shift+digit as the shifted symbol with the
    // Shift modifier cleared.
    let ctrl = modifiers(false, true, false, false);
    for (key, want) in [
        ("<", Resolved::Action(Action::Settings)),
        ("!", Resolved::Worker(0)),
        ("@", Resolved::Worker(1)),
        ("^", Resolved::Worker(5)),
        ("(", Resolved::Worker(8)),
    ] {
        let symbol = stroke(key, None, ctrl);
        assert_eq!(resolve(&symbol, false, SHIFT_US), Some(want), "case={key}");
        assert_eq!(resolve(&symbol, true, SHIFT_US), None, "case={key} mac");
        let got = resolve(&symbol, false, HeldKeys::default());
        assert_eq!(got, None, "case={key} no Shift held (IN-20)");
    }
}

#[test]
fn a_recorded_symbol_is_the_key_under_shift() {
    let ctrl = modifiers(false, true, false, false);
    for (key, want) in [
        (">", "ctrl+shift+."),
        ("?", "ctrl+shift+/"),
        ("_", "ctrl+shift+-"),
    ] {
        let got = chord_of(&stroke(key, None, ctrl), SHIFT_US);
        assert_eq!(got, Chord::parse(want).ok(), "case={key}");
    }
    let bare = stroke("shift", None, modifiers(true, false, false, false));
    assert_eq!(chord_of(&bare, SHIFT_US), None, "case=modifier only");
}

#[test]
fn symbols_of_a_non_us_layout_select_no_slot() {
    // German Shift+8 is `(`, which a US keyboard types with 9.
    let held = HeldKeys {
        shift: true,
        us_symbols: false,
    };
    let ctrl = modifiers(false, true, false, false);
    let got = resolve(&stroke("(", None, ctrl), false, held);
    assert_eq!(got, None, "case=symbol");
    let got = resolve(&stroke("8", None, ctrl), false, held);
    assert_eq!(got, Some(Resolved::Worker(7)), "case=digit");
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

#[test]
fn sc_14_to_sc_16_rebound_terminal_chords_reach_the_viewer() {
    let entries = [("copy", "ctrl+alt+c"), ("scroll_bottom", "ctrl+alt+b")]
        .map(|(name, chord)| (name.to_owned(), chord.to_owned()));
    let (shortcuts, rejected) = Shortcuts::load(&entries, Platform::Other);
    assert!(rejected.is_empty(), "case=load {rejected:?}");
    let typed = |source: &'static str| {
        let keystroke = gpui::Keystroke::parse(source).expect("keystroke");
        map_terminal_keystroke(&keystroke, false, &shortcuts, HeldKeys::default())
    };
    let copy = key_event(character("c"), false, false, false, true);
    assert_eq!(typed("ctrl-alt-c"), copy, "case=rebound-copy");
    let bottom = key_event(KeyName::End, true, false, false, false);
    assert_eq!(typed("ctrl-alt-b"), bottom, "case=rebound-scroll");
    for (case, old) in [("copy", "ctrl-shift-c"), ("scroll", "shift-end")] {
        assert_eq!(
            typed(old),
            TerminalKeyAction::ChromeConsumed,
            "case=old-{case}"
        );
    }
}
