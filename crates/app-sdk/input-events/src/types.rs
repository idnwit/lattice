use serde::{Deserialize, Serialize};

/// One input event addressed to a view-node key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEventRecord {
    /// Target view-node key.
    pub key: String,
    /// Event payload.
    pub event: InputEvent,
}

/// Input vocabulary v0 plus appended v1 events; order is normative and
/// append-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    /// Activation of a button or pressable host view.
    Press,
    /// Explicit one-line text submission.
    Submit {
        /// Submitted text.
        text: String,
    },
    /// Portable key identity plus independent modifier flags.
    Key {
        /// Key identity.
        name: KeyName,
        /// Whether shift was active.
        shift: bool,
        /// Whether control was active.
        ctrl: bool,
        /// Whether alt or option was active.
        alt: bool,
        /// Whether meta or command was active.
        meta: bool,
    },
    /// Measured terminal or host-surface size.
    Resize {
        /// Nonzero column count.
        cols: u32,
        /// Nonzero row count.
        rows: u32,
    },
    /// Pasted UTF-8 text (v1).
    Paste {
        /// Inserted text.
        text: String,
    },
    /// Focused terminal mouse event at zero-based cell offsets (v1).
    Mouse {
        /// Pointer action.
        action: MouseAction,
        /// Button associated with the action.
        button: MouseButton,
        /// Zero-based cell column.
        col: u32,
        /// Zero-based cell row.
        row: u32,
        /// Whether shift was active.
        shift: bool,
        /// Whether control was active.
        ctrl: bool,
        /// Whether alt or option was active.
        alt: bool,
        /// Whether meta or command was active.
        meta: bool,
    },
    /// A double or triple left press on a terminal view (v1).
    MultiPress {
        /// Click count, `2` or `3`.
        count: u32,
        /// Zero-based cell column.
        col: u32,
        /// Zero-based cell row.
        row: u32,
    },
}

/// Mouse action; variant order is normative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseAction {
    /// Button press.
    Press,
    /// Button release.
    Release,
    /// Pointer motion.
    Motion,
    /// Wheel scroll.
    Wheel,
}

/// Mouse button; variant order is normative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    /// No button.
    None,
    /// Left button.
    Left,
    /// Middle button.
    Middle,
    /// Right button.
    Right,
    /// Wheel up.
    WheelUp,
    /// Wheel down.
    WheelDown,
    /// Wheel left.
    WheelLeft,
    /// Wheel right.
    WheelRight,
}

/// Portable key names; variant order is normative and append-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyName {
    /// Enter or Return.
    Enter,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Backspace.
    Backspace,
    /// Forward delete.
    Delete,
    /// Arrow up.
    ArrowUp,
    /// Arrow down.
    ArrowDown,
    /// Arrow left.
    ArrowLeft,
    /// Arrow right.
    ArrowRight,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// One printable Unicode scalar value.
    Character(String),
    /// Function key F1 (v1).
    F1,
    /// Function key F2 (v1).
    F2,
    /// Function key F3 (v1).
    F3,
    /// Function key F4 (v1).
    F4,
    /// Function key F5 (v1).
    F5,
    /// Function key F6 (v1).
    F6,
    /// Function key F7 (v1).
    F7,
    /// Function key F8 (v1).
    F8,
    /// Function key F9 (v1).
    F9,
    /// Function key F10 (v1).
    F10,
    /// Function key F11 (v1).
    F11,
    /// Function key F12 (v1).
    F12,
}

impl InputEvent {
    /// Input-loss label for this event per IN-11, IN-12, IN-21..23.
    ///
    /// `None` means the event has no specified label; callers fall back to
    /// the target node key.
    pub fn label(&self) -> Option<String> {
        match self {
            Self::Press => None,
            Self::Submit { text } if text.is_empty() => Some("(empty line)".to_owned()),
            Self::Submit { .. } => Some("enter".to_owned()),
            Self::Key {
                name,
                shift,
                ctrl,
                alt,
                meta,
            } => Some(key_label(name, *shift, *ctrl, *alt, *meta)),
            Self::Resize { .. } => Some("resize".to_owned()),
            Self::Paste { .. } => Some("paste".to_owned()),
            Self::Mouse { .. } => Some("mouse".to_owned()),
            Self::MultiPress { .. } => Some("multi_press".to_owned()),
        }
    }

    /// Input-loss class token per IE-60.
    pub const fn class_token(&self) -> &'static str {
        match self {
            Self::Press => "press",
            Self::Submit { .. } => "submit",
            Self::Key { .. } => "key",
            Self::Resize { .. } => "resize",
            Self::Paste { .. } => "paste",
            Self::Mouse { .. } => "mouse",
            Self::MultiPress { .. } => "multi_press",
        }
    }
}

fn key_label(name: &KeyName, shift: bool, ctrl: bool, alt: bool, meta: bool) -> String {
    let mut parts = Vec::new();
    for (active, token) in [
        (ctrl, "ctrl"),
        (alt, "alt"),
        (shift, "shift"),
        (meta, "meta"),
    ] {
        if active {
            parts.push(token.to_owned());
        }
    }
    parts.push(name.token());
    parts.join("+")
}

impl KeyName {
    /// Lowercase token used in input-loss labels (IN-22).
    pub fn token(&self) -> String {
        match self {
            Self::Enter => "enter".to_owned(),
            Self::Escape => "escape".to_owned(),
            Self::Tab => "tab".to_owned(),
            Self::Backspace => "backspace".to_owned(),
            Self::Delete => "delete".to_owned(),
            Self::ArrowUp => "arrow_up".to_owned(),
            Self::ArrowDown => "arrow_down".to_owned(),
            Self::ArrowLeft => "arrow_left".to_owned(),
            Self::ArrowRight => "arrow_right".to_owned(),
            Self::Home => "home".to_owned(),
            Self::End => "end".to_owned(),
            Self::PageUp => "page_up".to_owned(),
            Self::PageDown => "page_down".to_owned(),
            Self::Character(text) => text.chars().next().map_or_else(String::new, |scalar| {
                scalar.to_ascii_lowercase().to_string()
            }),
            Self::F1 => "f1".to_owned(),
            Self::F2 => "f2".to_owned(),
            Self::F3 => "f3".to_owned(),
            Self::F4 => "f4".to_owned(),
            Self::F5 => "f5".to_owned(),
            Self::F6 => "f6".to_owned(),
            Self::F7 => "f7".to_owned(),
            Self::F8 => "f8".to_owned(),
            Self::F9 => "f9".to_owned(),
            Self::F10 => "f10".to_owned(),
            Self::F11 => "f11".to_owned(),
            Self::F12 => "f12".to_owned(),
        }
    }
}
