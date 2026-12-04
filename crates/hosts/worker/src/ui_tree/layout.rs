//! One tab's layout tree: the 07-layouts `Node` model, without `ForEach`, `props` and
//! `platform` (02-sync.md, TBD). A [`Layout`] is valid by construction.

use std::collections::BTreeSet;

use lattice_app::InstanceId;
use serde::{Deserialize, Serialize};

use super::UiError;

/// Deepest nesting a layout may have. Proposed: bounds the recursion over untrusted trees.
pub const MAX_LAYOUT_DEPTH: usize = 16;

/// Direction of a [`Node::Split`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDir {
    /// Children side by side.
    H,
    /// Children stacked top to bottom.
    V,
}

/// A layout node (07-layouts.md › Model).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    /// Children split along `dir`, sized by relative weights, one per child.
    Split {
        /// Direction.
        dir: SplitDir,
        /// Relative weights, one per child.
        sizes: Vec<u32>,
        /// At least one child.
        children: Vec<Node>,
    },
    /// Children as tabs; `active` indexes one of them.
    Tabs {
        /// Index of the shown child.
        active: u32,
        /// At least one child.
        children: Vec<Node>,
    },
    /// Children as mobile pages.
    Stack {
        /// At least one child.
        children: Vec<Node>,
    },
    /// Children in a `cols` × `rows` grid, row by row.
    Grid {
        /// Columns, at least 1.
        cols: u16,
        /// Rows, at least 1.
        rows: u16,
        /// At least one child, at most `cols × rows`.
        children: Vec<Node>,
    },
    /// One widget of an app instance on this worker (07-layouts.md, rule 5).
    Slot {
        /// App id, non-empty.
        app: String,
        /// Widget name, non-empty.
        widget: String,
        /// The instance on this worker.
        iid: InstanceId,
    },
}

impl Node {
    /// This node's own rule, children not included.
    fn shape_ok(&self) -> bool {
        match self {
            Self::Split {
                sizes, children, ..
            } => !children.is_empty() && sizes.len() == children.len(),
            Self::Tabs { active, children } => {
                usize::try_from(*active).is_ok_and(|a| a < children.len())
            }
            Self::Stack { children } => !children.is_empty(),
            Self::Grid {
                cols,
                rows,
                children,
            } => {
                let cells = usize::from(*cols).saturating_mul(usize::from(*rows));
                !children.is_empty() && children.len() <= cells
            }
            Self::Slot { app, widget, .. } => !app.is_empty() && !widget.is_empty(),
        }
    }

    fn children(&self) -> &[Node] {
        match self {
            Self::Split { children, .. }
            | Self::Tabs { children, .. }
            | Self::Stack { children }
            | Self::Grid { children, .. } => children,
            Self::Slot { .. } => &[],
        }
    }

    /// Checks this node and its children, `depth` levels down from the root.
    fn check(&self, depth: usize) -> Result<(), UiError> {
        if depth >= MAX_LAYOUT_DEPTH || !self.shape_ok() {
            return Err(UiError::InvalidLayout);
        }
        let next = depth.saturating_add(1);
        self.children().iter().try_for_each(|c| c.check(next))
    }

    fn collect_iids(&self, out: &mut BTreeSet<InstanceId>) {
        if let Self::Slot { iid, .. } = self {
            out.insert(*iid);
        }
        for child in self.children() {
            child.collect_iids(out);
        }
    }
}

/// A tab's layout: a [`Node`] tree that follows the 07-layouts model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Node", into = "Node")]
pub struct Layout {
    root: Node,
}

impl Layout {
    /// Checks `root`.
    ///
    /// # Errors
    ///
    /// [`UiError::InvalidLayout`]: an empty container, sizes that do not match the children,
    /// an `active` or a grid out of range, an empty app or widget, or nesting deeper than
    /// [`MAX_LAYOUT_DEPTH`].
    pub fn try_new(root: Node) -> Result<Self, UiError> {
        root.check(0)?;
        Ok(Self { root })
    }

    /// The root node.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Every instance a slot names, once each.
    pub fn iids(&self) -> BTreeSet<InstanceId> {
        let mut out = BTreeSet::new();
        self.root.collect_iids(&mut out);
        out
    }

    /// `Ok` when every slot names one of `instances`.
    pub(super) fn check_instances(&self, instances: &BTreeSet<InstanceId>) -> Result<(), UiError> {
        match self.iids().into_iter().find(|i| !instances.contains(i)) {
            Some(missing) => Err(UiError::InstanceNotFound(missing)),
            None => Ok(()),
        }
    }
}

impl TryFrom<Node> for Layout {
    type Error = UiError;

    fn try_from(root: Node) -> Result<Self, UiError> {
        Self::try_new(root)
    }
}

impl From<Layout> for Node {
    fn from(layout: Layout) -> Node {
        layout.root
    }
}
