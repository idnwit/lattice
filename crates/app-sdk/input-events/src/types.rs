use serde::{Deserialize, Serialize};

/// One input event addressed to a view-node key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEventRecord {
    /// Target view-node key.
    pub key: String,
    /// Event payload.
    pub event: InputEvent,
}

/// Input vocabulary v0; variant order is normative and append-only.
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
}
