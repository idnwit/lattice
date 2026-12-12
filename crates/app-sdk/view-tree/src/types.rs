use serde::{Deserialize, Serialize};

/// One complete view tree and its widget vocabulary version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewTree {
    /// Widget vocabulary version; version `0` is the only defined version.
    pub vocabulary_version: u32,
    /// Nodes in parent-before-child order.
    pub nodes: Vec<ViewNode>,
}

/// One keyed view node.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewNode {
    /// Non-empty unique node key.
    pub key: String,
    /// Parent key, absent exactly at the root.
    pub parent: Option<String>,
    /// Widget schema and properties.
    pub widget: Widget,
}

/// Widget vocabulary v0; variant order is normative and append-only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Widget {
    /// Vertical container.
    Column {
        /// Spacing-scale ordinal.
        gap: u32,
        /// Whether the container claims leftover main-axis space.
        grow: bool,
    },
    /// Horizontal container.
    Row {
        /// Spacing-scale ordinal.
        gap: u32,
        /// Whether the container claims leftover main-axis space.
        grow: bool,
    },
    /// Text leaf.
    Text {
        /// Text content.
        text: String,
        /// Token-role selector.
        tone: Tone,
    },
    /// Pressable button leaf.
    Button {
        /// Visible label.
        label: String,
        /// Whether activation is enabled.
        enabled: bool,
    },
    /// One-line input leaf.
    Input {
        /// Placeholder text.
        placeholder: String,
        /// Whether editing is enabled.
        enabled: bool,
    },
}

/// Text token role; variant order is normative and append-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    /// Default foreground role.
    Default,
    /// Muted foreground role.
    Muted,
}
