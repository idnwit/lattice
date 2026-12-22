//! Generic view-tree description for v0 and v1 widgets.
//!
//! Turns one projected surface into a nested element description. Every
//! widget goes through the same mapping; no branch names an app or a key.

use std::collections::BTreeMap;

use gpui::Rgba;
use lattice_view_tree::{Tone, TreeRowKind, ViewNode, Widget};

use crate::describe::selection::with_viewport;
use crate::describe::terminal::{
    LinesDesc, TerminalDesc, describe_lines, describe_terminal, tone_color,
};
use crate::tokens::SPACE_SCALE;

/// Main axis of a container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    /// `Column`.
    Vertical,
    /// `Row`.
    Horizontal,
}

/// One described view node.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NodeDesc {
    /// View-node key, the target of its input events.
    pub(crate) key: String,
    /// Length-encoded lineage of keys and widget variants: the identity of
    /// device-local state such as input drafts.
    pub(crate) lineage: String,
    /// Widget description.
    pub(crate) kind: NodeKind,
}

/// Widget description.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NodeKind {
    /// `Column` or `Row`.
    Stack {
        /// Main axis.
        axis: Axis,
        /// Gap in points, resolved through the VE-7 spacing scale.
        gap: f32,
        /// Claims leftover main-axis space (VE-9).
        grow: bool,
        /// Children in tree order.
        children: Vec<NodeDesc>,
    },
    /// `Text`.
    Text {
        /// Text content.
        text: String,
        /// Hue of its tone.
        hue: Rgba,
    },
    /// `Button`.
    Button {
        /// Label.
        label: String,
        /// Whether it emits `Press`.
        enabled: bool,
    },
    /// `Input`.
    Input {
        /// Placeholder.
        placeholder: String,
        /// Whether it emits `Submit`.
        enabled: bool,
    },
    /// `Lines`: monospace styled rows, clipped, no input.
    Lines(LinesDesc),
    /// `Terminal`: fixed cols x rows monospace grid with input targeting.
    Terminal(TerminalDesc),
    /// `TreeRow`: native interactive file-tree row leaf (v1).
    TreeRow(TreeRowDesc),
    /// Unsupported v1 widget rendered as an empty non-interactive element.
    Unsupported,
}

/// Description of a `TreeRow` leaf widget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TreeRowDesc {
    /// Visible row label.
    pub(crate) label: String,
    /// Indentation level.
    pub(crate) depth: u8,
    /// Directory, file, or symlink kind.
    pub(crate) kind: TreeRowKind,
    /// Whether the row is selected.
    pub(crate) selected: bool,
    /// Whether the row is dirty/modified.
    pub(crate) dirty: bool,
    /// Whether activation is enabled.
    pub(crate) enabled: bool,
}

/// Describes one projected surface in tree order.
///
/// A node whose parent is absent from the projection is a local surface root.
pub(crate) fn describe_tree(nodes: &[ViewNode]) -> Vec<NodeDesc> {
    let index: BTreeMap<&str, &ViewNode> =
        nodes.iter().map(|node| (node.key.as_str(), node)).collect();
    let mut children: BTreeMap<&str, Vec<&ViewNode>> = BTreeMap::new();
    let mut roots = Vec::new();
    for node in nodes {
        match node.parent.as_deref() {
            Some(parent) if index.contains_key(parent) => {
                children.entry(parent).or_default().push(node);
            }
            _ => roots.push(node),
        }
    }
    roots
        .into_iter()
        .map(|node| describe_node(node, "", &children))
        .collect()
}

fn describe_node(
    node: &ViewNode,
    parent_lineage: &str,
    children: &BTreeMap<&str, Vec<&ViewNode>>,
) -> NodeDesc {
    let lineage = format!(
        "{parent_lineage}/{}:{}:{}",
        variant(&node.widget),
        node.key.len(),
        node.key
    );
    let kind = describe_widget(node, &lineage, children);
    NodeDesc {
        key: node.key.clone(),
        lineage,
        kind,
    }
}

fn describe_stack(
    node: &ViewNode,
    gap: u32,
    grow: bool,
    lineage: &str,
    children: &BTreeMap<&str, Vec<&ViewNode>>,
) -> NodeKind {
    NodeKind::Stack {
        axis: match node.widget {
            Widget::Row { .. } => Axis::Horizontal,
            _ => Axis::Vertical,
        },
        gap: gap_points(gap),
        grow,
        children: children
            .get(node.key.as_str())
            .into_iter()
            .flatten()
            .map(|child| describe_node(child, lineage, children))
            .collect(),
    }
}

fn describe_widget(
    node: &ViewNode,
    lineage: &str,
    children: &BTreeMap<&str, Vec<&ViewNode>>,
) -> NodeKind {
    match &node.widget {
        Widget::Column { gap, grow } | Widget::Row { gap, grow } => {
            describe_stack(node, *gap, *grow, lineage, children)
        }
        Widget::Text { text, tone } => NodeKind::Text {
            text: text.clone(),
            hue: tone_hue(*tone),
        },
        Widget::Button { label, enabled } => NodeKind::Button {
            label: label.clone(),
            enabled: *enabled,
        },
        Widget::Input {
            placeholder,
            enabled,
        } => NodeKind::Input {
            placeholder: placeholder.clone(),
            enabled: *enabled,
        },
        Widget::Lines { lines } => NodeKind::Lines(describe_lines(lines)),
        Widget::Terminal { .. } | Widget::TerminalView { .. } => describe_screen(&node.widget),
        // TBD: host-view rendering has no registered handler in R9.
        Widget::HostView { .. } => NodeKind::Unsupported,
        Widget::TreeRow {
            label,
            depth,
            kind,
            selected,
            dirty,
            enabled,
        } => NodeKind::TreeRow(TreeRowDesc {
            label: label.clone(),
            depth: *depth,
            kind: *kind,
            selected: *selected,
            dirty: *dirty,
            enabled: *enabled,
        }),
    }
}

/// A `Terminal` or `TerminalView` screen; other widgets are unsupported.
fn describe_screen(widget: &Widget) -> NodeKind {
    match widget {
        Widget::Terminal {
            cols,
            rows,
            lines,
            cursor,
            font_size,
        } => NodeKind::Terminal(describe_terminal(*cols, *rows, lines, cursor, *font_size)),
        Widget::TerminalView {
            cols,
            rows,
            lines,
            cursor,
            font_size,
            new_rows,
            selection,
            ..
        } => NodeKind::Terminal(with_viewport(
            describe_terminal(*cols, *rows, lines, cursor, *font_size),
            *new_rows,
            *selection,
        )),
        _ => NodeKind::Unsupported,
    }
}

fn tone_hue(tone: Tone) -> Rgba {
    tone_color(tone)
}

/// VE-7 spacing ordinal to points: `0` is no gap, `n` is the `n`-th scale step.
fn gap_points(ordinal: u32) -> f32 {
    if ordinal == 0 {
        return 0.0;
    }
    let index = usize::try_from(ordinal.saturating_sub(1)).unwrap_or(usize::MAX);
    SPACE_SCALE
        .get(index)
        .or_else(|| SPACE_SCALE.last())
        .copied()
        .unwrap_or(0.0)
}

fn variant(widget: &Widget) -> u8 {
    match widget {
        Widget::Column { .. } => 0,
        Widget::Row { .. } => 1,
        Widget::Text { .. } => 2,
        Widget::Button { .. } => 3,
        Widget::Input { .. } => 4,
        Widget::Lines { .. } => 5,
        Widget::Terminal { .. } => 6,
        Widget::HostView { .. } => 7,
        Widget::TreeRow { .. } => 8,
        Widget::TerminalView { .. } => 9,
    }
}

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;
