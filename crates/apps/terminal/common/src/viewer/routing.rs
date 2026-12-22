//! Pure pointer, wheel, and key routing of TV-4 to TV-10 and TV-27.

use lattice_input_events::{KeyName, MouseAction, MouseButton};

/// Rows or arrow keys per wheel event.
pub(super) const WHEEL_ROWS: u32 = 3;

/// A viewer-local scroll request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scroll {
    /// Toward older rows.
    Up(u64),
    /// Toward the live screen.
    Down(u64),
    /// To the oldest retained row.
    Oldest,
    /// Back to the live screen.
    Live,
}

/// Independent modifier flags of one event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Mods {
    pub(super) shift: bool,
    pub(super) ctrl: bool,
    pub(super) alt: bool,
    pub(super) meta: bool,
}

/// What one key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyRoute {
    /// The copy chord; never delivered.
    Copy,
    /// A scroll key on the main screen; never delivered.
    Scroll(Scroll),
    /// Sent to the program.
    Deliver,
}

/// What one pointer or wheel event does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MouseRoute {
    /// A `mouse` intent.
    Intent,
    /// A viewer-local scroll.
    Scroll(Scroll),
    /// `WHEEL_ROWS` presses of one arrow key.
    Arrows(Arrow),
    /// A step of the local selection.
    Select(Gesture),
    /// A scroll that also moves the head of the drag.
    DragScroll(Scroll),
    /// Ignored.
    Nothing,
}

/// A wheel direction on the alternate screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

impl Arrow {
    pub(super) const fn key(self) -> KeyName {
        match self {
            Self::Up => KeyName::ArrowUp,
            Self::Down => KeyName::ArrowDown,
            Self::Left => KeyName::ArrowLeft,
            Self::Right => KeyName::ArrowRight,
        }
    }
}

/// One step of a local selection drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gesture {
    /// Press; `extend` keeps the current anchor.
    Press { extend: bool },
    /// Pointer moved with the button down.
    Motion,
    /// Button released.
    Release,
}

/// Committed state the routing table reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Modes {
    pub(super) mouse: bool,
    pub(super) alternate: bool,
}

/// Routes a key; `page` is one viewport minus one row.
pub(super) fn route_key(name: &KeyName, mods: Mods, alternate: bool, page: u64) -> KeyRoute {
    if is_copy_request(name, mods) {
        return KeyRoute::Copy;
    }
    let shift_only = mods.shift && !mods.ctrl && !mods.alt && !mods.meta;
    if !shift_only || alternate {
        return KeyRoute::Deliver;
    }
    match name {
        KeyName::PageUp => KeyRoute::Scroll(Scroll::Up(page)),
        KeyName::PageDown => KeyRoute::Scroll(Scroll::Down(page)),
        KeyName::Home => KeyRoute::Scroll(Scroll::Oldest),
        KeyName::End => KeyRoute::Scroll(Scroll::Live),
        _ => KeyRoute::Deliver,
    }
}

/// `meta+c` alone: the deck translates the user's copy chord into it (TV-27).
fn is_copy_request(name: &KeyName, mods: Mods) -> bool {
    let meta_only = mods.meta && !mods.ctrl && !mods.shift && !mods.alt;
    matches!(name, KeyName::Character(text) if meta_only && text.eq_ignore_ascii_case("c"))
}

/// Routes a pointer or wheel event by the first matching table row.
pub(super) fn route_mouse(
    action: MouseAction,
    button: MouseButton,
    shift: bool,
    modes: Modes,
    dragging: bool,
    held: bool,
) -> MouseRoute {
    if action == MouseAction::Wheel {
        return match dragging {
            true => route_drag_wheel(button, shift, modes.alternate),
            false => route_wheel(button, shift, modes),
        };
    }
    let local = button == MouseButton::Left && (shift || !modes.mouse);
    match action {
        MouseAction::Press if local => MouseRoute::Select(Gesture::Press { extend: shift }),
        // TV-61, TV-62: a release pairs with a press the program got.
        MouseAction::Release if held && modes.mouse => MouseRoute::Intent,
        // A drag stays local until its release, whatever changed meanwhile.
        MouseAction::Motion if dragging => MouseRoute::Select(Gesture::Motion),
        MouseAction::Release if dragging => MouseRoute::Select(Gesture::Release),
        MouseAction::Release => MouseRoute::Nothing,
        _ if modes.mouse && !shift => MouseRoute::Intent,
        _ => MouseRoute::Nothing,
    }
}

/// TV-24, TV-43: a wheel during a drag stays in the viewer.
fn route_drag_wheel(button: MouseButton, shift: bool, alternate: bool) -> MouseRoute {
    let modes = Modes {
        mouse: false,
        alternate: false,
    };
    match route_wheel(button, shift, modes) {
        MouseRoute::Scroll(scroll) if !alternate => MouseRoute::DragScroll(scroll),
        _ => MouseRoute::Nothing,
    }
}

fn route_wheel(button: MouseButton, shift: bool, modes: Modes) -> MouseRoute {
    let rows = u64::from(WHEEL_ROWS);
    if shift {
        // Hosts turn a shifted vertical wheel into a horizontal one, with
        // left standing for up.
        return match button {
            _ if modes.alternate => MouseRoute::Nothing,
            MouseButton::WheelUp | MouseButton::WheelLeft => MouseRoute::Scroll(Scroll::Up(rows)),
            MouseButton::WheelDown | MouseButton::WheelRight => {
                MouseRoute::Scroll(Scroll::Down(rows))
            }
            _ => MouseRoute::Nothing,
        };
    }
    if modes.mouse {
        return MouseRoute::Intent;
    }
    if modes.alternate {
        return match button {
            MouseButton::WheelUp => MouseRoute::Arrows(Arrow::Up),
            MouseButton::WheelDown => MouseRoute::Arrows(Arrow::Down),
            MouseButton::WheelLeft => MouseRoute::Arrows(Arrow::Left),
            MouseButton::WheelRight => MouseRoute::Arrows(Arrow::Right),
            _ => MouseRoute::Nothing,
        };
    }
    match button {
        MouseButton::WheelUp => MouseRoute::Scroll(Scroll::Up(rows)),
        MouseButton::WheelDown => MouseRoute::Scroll(Scroll::Down(rows)),
        _ => MouseRoute::Nothing,
    }
}
