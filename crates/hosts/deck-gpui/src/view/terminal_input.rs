//! Pure terminal input translation: GPUI keys, pointer positions, and wheel
//! deltas to canonical `lattice-input-events` v1 payloads.
//!
//! Chord precedence follows `docs/specs/ui/02-input.md` and `11-shortcuts.md`:
//! a bound chord runs its action and never reaches the pane; other keys keep
//! their modifiers and bare Ctrl combinations pass to the terminal (IN-9,
//! IN-10, IN-20, IE-52, SC-13 to SC-16).

use gpui::{Keystroke, Modifiers, MouseButton as GpuiMouseButton};
use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};

use crate::shortcuts::{
    Action, Chord, Key, Mods, NamedKey, OptionKey, Platform, Resolved, Shortcuts,
};

/// Keyboard state the keystroke itself does not carry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldKeys {
    /// Shift is physically held; GPUI clears it from caseless keystrokes.
    pub(crate) shift: bool,
    /// The active layout's digit row and comma match a US keyboard.
    pub(crate) us_symbols: bool,
}

/// Whether the XKB layout `name` puts the US symbols on Shift+digit and
/// Shift+comma.
pub(crate) fn has_us_symbols(name: &str) -> bool {
    [
        "English (US",
        "English (Dvorak",
        "English (Colemak",
        "Vietnamese (US)",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

/// Outcome of one terminal keystroke before clipboard access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalKeyAction {
    /// One key-down or auto-repeat key event (IE-55).
    Key(InputEvent),
    /// Deck paste chord: read the clipboard and emit `Paste` (IE-52).
    Paste,
    /// A deck chord; never reaches the terminal (IN-9, SC-13).
    ChromeConsumed,
    /// Not a terminal key, such as a bare modifier press.
    Ignored,
}

/// Maps one GPUI keystroke for a focused terminal.
pub(crate) fn map_terminal_keystroke(
    keystroke: &Keystroke,
    macos: bool,
    shortcuts: &Shortcuts,
    held: HeldKeys,
) -> TerminalKeyAction {
    let platform = Platform::from_mac(macos);
    if let Some(resolved) =
        chord_of(keystroke, held).and_then(|chord| shortcuts.resolve(chord, platform))
    {
        return match resolved {
            Resolved::Action(action) => terminal_action(action),
            _ => TerminalKeyAction::ChromeConsumed,
        };
    }
    let modifiers = &keystroke.modifiers;
    let Some((name, alt)) = typed_key(keystroke, macos, shortcuts.option_key()) else {
        return TerminalKeyAction::Ignored;
    };
    TerminalKeyAction::Key(InputEvent::Key {
        name,
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt,
        meta: modifiers.platform,
    })
}

/// What a bound action does in a focused terminal (SC-14, SC-15).
fn terminal_action(action: Action) -> TerminalKeyAction {
    let scroll = |name| key_event(name, true, false);
    match action {
        Action::Paste => TerminalKeyAction::Paste,
        Action::Copy => key_event(KeyName::Character("c".to_owned()), false, true),
        Action::ScrollPageUp => scroll(KeyName::PageUp),
        Action::ScrollPageDown => scroll(KeyName::PageDown),
        Action::ScrollTop => scroll(KeyName::Home),
        Action::ScrollBottom => scroll(KeyName::End),
        _ => TerminalKeyAction::ChromeConsumed,
    }
}

fn key_event(name: KeyName, shift: bool, meta: bool) -> TerminalKeyAction {
    TerminalKeyAction::Key(InputEvent::Key {
        name,
        shift,
        ctrl: false,
        alt: false,
        meta,
    })
}

/// The key name `keystroke` types and whether Alt goes with it.
///
/// On macOS, Option is Alt or composes text as the user chose (SC-18).
fn typed_key(keystroke: &Keystroke, macos: bool, option: OptionKey) -> Option<(KeyName, bool)> {
    let alt = keystroke.modifiers.alt;
    let name = key_name(keystroke)?;
    if !macos || !alt {
        return Some((name, alt));
    }
    // Only a printable key composes; named keys keep Option as Alt.
    let Some(plain) = single_printable(&keystroke.key) else {
        return Some((name, alt));
    };
    match option {
        OptionKey::Alt => {
            let plain = if keystroke.modifiers.shift {
                plain.to_ascii_uppercase()
            } else {
                plain
            };
            Some((KeyName::Character(plain.to_string()), true))
        }
        OptionKey::Text => {
            let composed = name != KeyName::Character(plain.to_string());
            Some((name, !composed))
        }
    }
}

/// The chord `keystroke` is, with Shift restored for the symbols GPUI on
/// Linux reports with the modifier cleared.
pub(crate) fn chord_of(keystroke: &Keystroke, held: HeldKeys) -> Option<Chord> {
    let modifiers = &keystroke.modifiers;
    let mut key = chord_key(&keystroke.key)?;
    if modifiers.function && matches!(key, Key::Char(_)) {
        return None;
    }
    let mut shift = modifiers.shift;
    if held.shift
        && !shift
        && let Key::Char(symbol) = key
        && !symbol.is_alphabetic()
    {
        shift = true;
        // Another layout keeps the reported symbol, so no US slot matches.
        if held.us_symbols {
            key = Key::Char(unshifted_symbol(symbol).unwrap_or(symbol));
        }
    }
    let mods = Mods {
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift,
        cmd: modifiers.platform,
    };
    Some(Chord { mods, key })
}

/// The chord key of a GPUI key name; bare modifiers name none.
fn chord_key(name: &str) -> Option<Key> {
    let lower: String = name.chars().flat_map(char::to_lowercase).collect();
    let named = match lower.as_str() {
        "return" => Some(NamedKey::Enter),
        "esc" => Some(NamedKey::Escape),
        "forwarddelete" | "forward_delete" => Some(NamedKey::Delete),
        "arrowup" | "arrow_up" => Some(NamedKey::Up),
        "arrowdown" | "arrow_down" => Some(NamedKey::Down),
        "arrowleft" | "arrow_left" => Some(NamedKey::Left),
        "arrowright" | "arrow_right" => Some(NamedKey::Right),
        "page_up" => Some(NamedKey::PageUp),
        "page_down" => Some(NamedKey::PageDown),
        _ => None,
    };
    if let Some(named) = named {
        return Some(Key::Named(named));
    }
    match lower.as_str() {
        "comma" => Some(Key::Char(',')),
        // Stored spellings, never names GPUI reports.
        "plus" | "1-9" => None,
        other => Key::from_name(other),
    }
}

/// The key a US keyboard types `symbol` with while Shift is held.
fn unshifted_symbol(symbol: char) -> Option<char> {
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    const PLAIN: &str = "`1234567890-=[]\\;',./";
    let index = SHIFTED.chars().position(|shifted| shifted == symbol)?;
    PLAIN.chars().nth(index)
}

fn key_name(keystroke: &Keystroke) -> Option<KeyName> {
    let lower = keystroke.key.to_ascii_lowercase();
    let named = match lower.as_str() {
        "enter" | "return" => Some(KeyName::Enter),
        "escape" | "esc" => Some(KeyName::Escape),
        "tab" => Some(KeyName::Tab),
        "backspace" => Some(KeyName::Backspace),
        "delete" | "forwarddelete" | "forward_delete" => Some(KeyName::Delete),
        "up" | "arrowup" | "arrow_up" => Some(KeyName::ArrowUp),
        "down" | "arrowdown" | "arrow_down" => Some(KeyName::ArrowDown),
        "left" | "arrowleft" | "arrow_left" => Some(KeyName::ArrowLeft),
        "right" | "arrowright" | "arrow_right" => Some(KeyName::ArrowRight),
        "home" => Some(KeyName::Home),
        "end" => Some(KeyName::End),
        "pageup" | "page_up" => Some(KeyName::PageUp),
        "pagedown" | "page_down" => Some(KeyName::PageDown),
        "f1" => Some(KeyName::F1),
        "f2" => Some(KeyName::F2),
        "f3" => Some(KeyName::F3),
        "f4" => Some(KeyName::F4),
        "f5" => Some(KeyName::F5),
        "f6" => Some(KeyName::F6),
        "f7" => Some(KeyName::F7),
        "f8" => Some(KeyName::F8),
        "f9" => Some(KeyName::F9),
        "f10" => Some(KeyName::F10),
        "f11" => Some(KeyName::F11),
        "f12" => Some(KeyName::F12),
        "space" => Some(KeyName::Character(" ".to_owned())),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(scalar) = keystroke.key_char.as_deref().and_then(single_printable) {
        return Some(KeyName::Character(scalar.to_string()));
    }
    single_printable(&keystroke.key).map(|scalar| KeyName::Character(scalar.to_string()))
}

fn single_printable(text: &str) -> Option<char> {
    let mut scalars = text.chars();
    let scalar = scalars.next()?;
    (scalars.next().is_none() && !scalar.is_control()).then_some(scalar)
}

/// Measured cell box of one terminal grid, in window points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellGrid {
    /// Surface origin x.
    pub(crate) origin_x: f32,
    /// Surface origin y.
    pub(crate) origin_y: f32,
    /// Cell width.
    pub(crate) cell_w: f32,
    /// Cell height.
    pub(crate) cell_h: f32,
    /// Grid column count.
    pub(crate) cols: u32,
    /// Grid row count.
    pub(crate) rows: u32,
}

/// Maps a window point into a zero-based terminal cell inside the grid.
pub(crate) fn cell_at(x: f32, y: f32, grid: &CellGrid) -> Option<(u32, u32)> {
    if !x.is_finite()
        || !y.is_finite()
        || !grid.cell_w.is_finite()
        || !grid.cell_h.is_finite()
        || grid.cell_w <= 0.0
        || grid.cell_h <= 0.0
    {
        return None;
    }
    let dx = x - grid.origin_x;
    let dy = y - grid.origin_y;
    if dx < 0.0 || dy < 0.0 {
        return None;
    }
    let col = (dx / grid.cell_w).floor();
    let row = (dy / grid.cell_h).floor();
    if col.is_nan() || row.is_nan() || col >= grid.cols as f32 || row >= grid.rows as f32 {
        return None;
    }
    Some((col as u32, row as u32))
}

/// Maps a GPUI pointer button to the v1 mouse button vocabulary.
pub(crate) fn map_mouse_button(button: GpuiMouseButton) -> Option<MouseButton> {
    match button {
        GpuiMouseButton::Left => Some(MouseButton::Left),
        GpuiMouseButton::Right => Some(MouseButton::Right),
        GpuiMouseButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// Builds one mouse event with independent modifier flags.
pub(crate) fn mouse_event(
    action: MouseAction,
    button: MouseButton,
    col: u32,
    row: u32,
    modifiers: &Modifiers,
) -> InputEvent {
    InputEvent::Mouse {
        action,
        button,
        col,
        row,
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        meta: modifiers.platform,
    }
}

/// Maps GPUI scroll deltas to a wheel button; positive y scrolls up.
pub(crate) fn wheel_button(dx: f32, dy: f32) -> Option<MouseButton> {
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    if dy.abs() >= dx.abs() {
        Some(if dy > 0.0 {
            MouseButton::WheelUp
        } else {
            MouseButton::WheelDown
        })
    } else if dx > 0.0 {
        Some(MouseButton::WheelLeft)
    } else {
        Some(MouseButton::WheelRight)
    }
}

#[cfg(test)]
#[path = "terminal_input_tests.rs"]
mod tests;
