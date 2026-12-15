//! Pure terminal input translation: GPUI keys, pointer positions, and wheel
//! deltas to canonical `lattice-input-events` v1 payloads.
//!
//! Chrome precedence follows `docs/specs/ui/02-input.md`: the terminal paste
//! chord is read first, then only the finite chrome chord map of IN-1 stays
//! with the deck; non-chord keys keep their modifiers and bare Ctrl
//! combinations pass to the terminal (IN-3, IN-9, IN-10, IN-20, IE-52).

use gpui::{Keystroke, Modifiers, MouseButton as GpuiMouseButton};
use lattice_input_events::{InputEvent, KeyName, MouseAction, MouseButton};

/// Outcome of one terminal keystroke before clipboard access.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TerminalKeyAction {
    /// One key-down or auto-repeat key event (IE-55).
    Key(InputEvent),
    /// Deck paste chord: read the clipboard and emit `Paste` (IE-52).
    Paste,
    /// Reserved deck-level chord; never reaches the terminal (IN-9, IN-20).
    ChromeConsumed,
    /// Not a terminal key, such as a bare modifier press.
    Ignored,
}

/// Maps one GPUI keystroke for a focused terminal.
pub(crate) fn map_terminal_keystroke(keystroke: &Keystroke, macos: bool) -> TerminalKeyAction {
    if is_terminal_paste_chord(keystroke, macos) {
        return TerminalKeyAction::Paste;
    }
    if is_deck_chord(keystroke, macos) {
        return TerminalKeyAction::ChromeConsumed;
    }
    let Some(name) = key_name(keystroke) else {
        return TerminalKeyAction::Ignored;
    };
    let modifiers = &keystroke.modifiers;
    TerminalKeyAction::Key(InputEvent::Key {
        name,
        shift: modifiers.shift,
        ctrl: modifiers.control,
        alt: modifiers.alt,
        meta: modifiers.platform,
    })
}

/// Whether a keystroke is one of the finite chrome chords of IN-1.
///
/// Platform mapping follows IN-3: Super/Command chords on every platform and
/// the Ctrl+Shift fallback for the same chord keys elsewhere (never on macOS).
fn is_deck_chord(keystroke: &Keystroke, macos: bool) -> bool {
    let key = keystroke.key.to_ascii_lowercase();
    let modifiers = &keystroke.modifiers;
    is_platform_chord(&key, modifiers)
        || is_ctrl_shift_fallback_chord(&key, modifiers, macos)
        || is_alt_arrow_chord(&key, modifiers)
}

fn is_platform_chord(key: &str, modifiers: &Modifiers) -> bool {
    if !modifiers.platform || modifiers.control || modifiers.alt || modifiers.function {
        return false;
    }
    match key {
        "k" | "b" | "t" | "," | "comma" => !modifiers.shift,
        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => !modifiers.shift,
        // Cmd+D / Cmd+Shift+D and Cmd+W / Cmd+Shift+W are both chords.
        "d" | "w" => true,
        // Cmd+Shift+Enter zooms the focused pane.
        "enter" | "return" => modifiers.shift,
        _ => false,
    }
}

fn is_ctrl_shift_fallback_chord(key: &str, modifiers: &Modifiers, macos: bool) -> bool {
    if macos
        || modifiers.platform
        || !modifiers.control
        || !modifiers.shift
        || modifiers.alt
        || modifiers.function
    {
        return false;
    }
    matches!(
        key,
        "k" | "b"
            | "t"
            | ","
            | "comma"
            | "d"
            | "w"
            | "enter"
            | "return"
            | "1"
            | "2"
            | "3"
            | "4"
            | "5"
            | "6"
            | "7"
            | "8"
            | "9"
    )
}

fn is_alt_arrow_chord(key: &str, modifiers: &Modifiers) -> bool {
    modifiers.alt
        && !modifiers.platform
        && !modifiers.control
        && !modifiers.shift
        && !modifiers.function
        && matches!(
            key,
            "left" | "right" | "arrowleft" | "arrowright" | "arrow_left" | "arrow_right"
        )
}

/// Platform paste chord: Cmd+V on macOS, Super+V or Ctrl+Shift+V elsewhere.
///
/// Bare Ctrl+V on Linux and Windows stays a terminal key per IN-20.
pub(crate) fn is_terminal_paste_chord(keystroke: &Keystroke, macos: bool) -> bool {
    let modifiers = &keystroke.modifiers;
    if !keystroke.key.eq_ignore_ascii_case("v") || modifiers.alt || modifiers.function {
        return false;
    }
    if macos {
        modifiers.platform && !modifiers.control && !modifiers.shift
    } else {
        (modifiers.platform && !modifiers.control && !modifiers.shift)
            || (modifiers.control && modifiers.shift && !modifiers.platform)
    }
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
