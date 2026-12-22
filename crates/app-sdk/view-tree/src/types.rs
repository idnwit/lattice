use serde::{Deserialize, Serialize};

/// One complete view tree and its widget vocabulary version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewTree {
    /// Widget vocabulary version; defined versions are `0` and `1`.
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

/// Widget vocabulary v0 plus appended v1 widgets; order is normative and
/// append-only.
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
    /// Monospace styled rows (v1).
    Lines {
        /// Rows top to bottom.
        lines: Vec<Line>,
    },
    /// Focusable monospace terminal grid (v1).
    Terminal {
        /// Fixed column count.
        cols: u32,
        /// Fixed row count.
        rows: u32,
        /// Rows top to bottom.
        lines: Vec<Line>,
        /// Cursor state.
        cursor: TerminalCursor,
        /// Font size in points.
        font_size: u32,
    },
    /// Native host-rendered view (v1).
    HostView {
        /// Host-view envelope.
        view: HostView,
    },
    /// Interactive file-tree row leaf (v1).
    TreeRow {
        /// Visible row label.
        label: String,
        /// Indentation level (`0..=MAX_TREE_DEPTH`).
        depth: u8,
        /// Directory, file, or symlink kind.
        kind: TreeRowKind,
        /// Whether the row is selected.
        selected: bool,
        /// Whether the row is dirty/modified (`●` indicator only).
        dirty: bool,
        /// Whether activation is enabled.
        enabled: bool,
    },
    /// Terminal grid with a viewer-owned scroll position and selection (v1).
    TerminalView {
        /// Column count.
        cols: u32,
        /// Row count.
        rows: u32,
        /// Exactly `rows` styled lines of the shown rows.
        lines: Vec<Line>,
        /// Cursor state.
        cursor: TerminalCursor,
        /// Monospace font size in points.
        font_size: u32,
        /// Rows between the first shown row and the first live row.
        scrolled_rows: u32,
        /// Rows appended since the viewer left the live screen.
        new_rows: u32,
        /// Visible part of the local selection.
        selection: Option<CellRange>,
    },
}

/// A selected cell range of a [`Widget::TerminalView`] in reading order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRange {
    /// First selected row.
    pub start_row: u32,
    /// First selected column.
    pub start_col: u32,
    /// Last selected row.
    pub end_row: u32,
    /// Column after the last selected cell.
    pub end_col: u32,
}

/// Kind of a [`Widget::TreeRow`] node; variant order is normative and
/// append-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TreeRowKind {
    /// Directory row with expand/collapse caret.
    Dir {
        /// Whether the directory is expanded.
        expanded: bool,
    },
    /// Regular file row.
    File,
    /// Symbolic link row.
    Symlink,
}

/// Text token role; variant order is normative and append-only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    /// Default foreground role.
    Default,
    /// Muted foreground role.
    Muted,
    /// Terminal foreground role.
    Term,
    /// Dim foreground role.
    Dim,
    /// Accent role.
    Accent,
    /// Base background role.
    Base,
    /// ANSI palette index, valid in `0..=15`.
    Ansi(u8),
    /// Data-derived terminal RGB color.
    Rgb {
        /// Red channel.
        r: u8,
        /// Green channel.
        g: u8,
        /// Blue channel.
        b: u8,
    },
}

/// One monospace row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// Styled runs left to right.
    pub runs: Vec<Run>,
}

/// One styled run of monospace cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// Nonempty cluster text.
    pub text: String,
    /// Foreground tone.
    pub tone: Tone,
    /// Optional background tone.
    pub bg: Option<Tone>,
    /// Attribute bits `0..=3`; bits `4..=7` are reserved and zero.
    pub attrs: u8,
}

/// Terminal cursor state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalCursor {
    /// Zero-based row.
    pub row: u32,
    /// Zero-based column.
    pub col: u32,
    /// Whether the cursor is visible.
    pub visible: bool,
    /// Cursor shape.
    pub shape: CursorShape,
    /// Whether the cursor blinks.
    pub blink: bool,
}

/// Terminal cursor shape; variant order is normative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorShape {
    /// Default shape.
    Default,
    /// Block cursor.
    Block,
    /// Underline cursor.
    Underline,
    /// Bar cursor.
    Bar,
}

/// Native host-rendered view envelope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostView {
    /// Registered host-view kind.
    pub kind: String,
    /// Opaque host-view payload bytes.
    pub payload: Vec<u8>,
}
