use std::collections::{BTreeMap, BTreeSet};

use crate::error::ViewTreeError;
use crate::types::{ViewNode, ViewTree, Widget};
use crate::validate::validate_tree;

/// Deterministic reconciliation instructions for a host element tree.
///
/// Apply [`DiffPlan::ops`] in order against the baseline element tree. The
/// exact interpretation of every operation is documented in the crate README.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffPlan {
    /// Ordered reconciliation operations.
    pub ops: Vec<DiffOp>,
}

/// One deterministic reconciliation operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOp {
    /// Destroy the element at `key` and its whole subtree, idempotently.
    DestroySubtree {
        /// Root key of the destroyed subtree.
        key: String,
    },
    /// Create exactly one new element beneath its parent.
    CreateNode {
        /// Node data to create.
        node: ViewNode,
    },
    /// Destroy the keyed subtree and create this complete replacement subtree
    /// fresh, never adopting descendant elements. The destroy phase is
    /// idempotent: the keyed root may already be absent because an earlier
    /// outermost [`DiffOp::DestroySubtree`] covered it.
    RecreateSubtree {
        /// Root key of the recreated subtree.
        key: String,
        /// Complete after-tree subtree in parent-before-child order.
        nodes: Vec<ViewNode>,
    },
    /// Replace same-variant properties while preserving element identity.
    UpdateNode {
        /// Key of the updated element.
        key: String,
        /// Complete after-tree widget value.
        widget: Widget,
    },
    /// Arrange direct children without recreating them.
    ArrangeChildren {
        /// Parent container key.
        parent: String,
        /// Exact direct-child key order.
        child_keys: Vec<String>,
    },
}

/// Builds a deterministic diff plan from an optional baseline to `after`.
///
/// `None` is the empty baseline used before the first accepted tree and after
/// an incompatible tree cleared the host baseline.
///
/// Both trees must be accepted version-`0` or version-`1` trees as produced by
/// [`crate::decode_tree`]'s `TreeDecode::Accepted` path. [`crate::validate_tree`]
/// enforces the version-0 subset rule (VE-36), while the host acceptance range
/// belongs to the decode boundary, so callers must never construct or diff
/// trees of other versions.
///
/// # Errors
///
/// Returns a validation error if either supplied tree is structurally invalid.
pub fn diff_trees(before: Option<&ViewTree>, after: &ViewTree) -> Result<DiffPlan, ViewTreeError> {
    if let Some(before) = before {
        validate_tree(before)?;
    }
    validate_tree(after)?;
    let before_index = before.map(index_by_key);
    let after_index = index_by_key(after);
    let recreations = recreation_keys(before, after);
    let mut ops = destroy_ops(before, after, &after_index, &recreations);
    ops.extend(node_ops(before, after, &recreations));
    ops.extend(arrangement_ops(
        before,
        before_index.as_ref(),
        after,
        &recreations,
    ));
    Ok(DiffPlan { ops })
}

fn index_by_key(tree: &ViewTree) -> BTreeMap<&str, usize> {
    tree.nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.key.as_str(), index))
        .collect()
}

fn recreation_keys(before: Option<&ViewTree>, after: &ViewTree) -> Vec<String> {
    let Some(before) = before else {
        return Vec::new();
    };
    let before_index = index_by_key(before);
    after
        .nodes
        .iter()
        .filter(|node| {
            before_index
                .get(node.key.as_str())
                .is_some_and(|index| recreates(&before.nodes[*index], node))
        })
        .map(|node| node.key.clone())
        .collect()
}

fn recreates(before: &ViewNode, after: &ViewNode) -> bool {
    if before.parent != after.parent
        || variant_index(&before.widget) != variant_index(&after.widget)
    {
        return true;
    }
    matches!(
        (&before.widget, &after.widget),
        (
            Widget::HostView { view: before },
            Widget::HostView { view: after }
        ) if before.kind != after.kind
    )
}

fn variant_index(widget: &Widget) -> u8 {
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

fn destroy_ops(
    before: Option<&ViewTree>,
    after: &ViewTree,
    after_index: &BTreeMap<&str, usize>,
    recreations: &[String],
) -> Vec<DiffOp> {
    let Some(before) = before else {
        return Vec::new();
    };
    // Destructions are all emitted before any creation so that no key is
    // ever reused while its old incarnation still exists. Only top
    // recreation roots — recreation keys with no recreation ancestor in the
    // after tree — emit `RecreateSubtree`, and each such operation begins
    // by destroying the old element at its own key, so a top root never
    // needs a separate destroy. Exactly two kinds of before elements are
    // explicit destroy candidates:
    //
    // - Absent elements: before keys that never reappear in the after tree.
    // - Non-top recreation keys whose old incarnation is *not* inside the
    //   before-tree subtree of their after-side top recreation root. Their
    //   key is reused when that root's recreated subtree is built, and no
    //   other destruction is guaranteed to run first: a different donor
    //   recreation root may destroy the old incarnation only after the key
    //   has already been reused, killing the fresh element instead. A
    //   non-top key inside its top root's before subtree is safely covered
    //   because the root's own destroy phase removes it atomically before
    //   the subtree — including the reused key — is created.
    let mut candidates: BTreeSet<&str> = BTreeSet::new();
    for node in &before.nodes {
        let key = node.key.as_str();
        if !after_index.contains_key(key) {
            candidates.insert(key);
            continue;
        }
        if is_recreation(key, recreations)
            && let Some(top) = top_recreation_root(after, key, recreations)
            && !is_ancestor(before, top, key)
        {
            candidates.insert(key);
        }
    }
    // Emit destroys only for candidates with no before-tree ancestor that is
    // itself a candidate, so destructions are outermost and non-overlapping.
    let mut ops = Vec::new();
    for node in &before.nodes {
        let key = node.key.as_str();
        if candidates.contains(key) && !has_candidate_ancestor(before, key, &candidates) {
            ops.push(DiffOp::DestroySubtree {
                key: node.key.clone(),
            });
        }
    }
    ops
}

fn is_recreation(key: &str, recreations: &[String]) -> bool {
    recreations.iter().any(|recreation| recreation == key)
}

/// The outermost recreation ancestor of `key` in the after tree: the top
/// recreation root whose recreated subtree includes `key`. `None` when no
/// recreation ancestor exists, which callers rule out beforehand.
fn top_recreation_root<'a>(
    after: &'a ViewTree,
    key: &str,
    recreations: &[String],
) -> Option<&'a str> {
    let mut current = key;
    let mut top = None;
    while let Some(parent) = parent_of(after, current) {
        if is_recreation(parent, recreations) {
            top = Some(parent);
        }
        current = parent;
    }
    top
}

fn has_candidate_ancestor(tree: &ViewTree, key: &str, candidates: &BTreeSet<&str>) -> bool {
    let mut current = key;
    while let Some(parent) = parent_of(tree, current) {
        if candidates.contains(parent) {
            return true;
        }
        current = parent;
    }
    false
}

fn node_ops(before: Option<&ViewTree>, after: &ViewTree, recreations: &[String]) -> Vec<DiffOp> {
    let before_index = before.map(index_by_key);
    let mut ops = Vec::new();
    for node in &after.nodes {
        if has_recreation_ancestor(after, &node.key, recreations) {
            continue;
        }
        let before_node = match (before, before_index.as_ref()) {
            (Some(tree), Some(index)) => index
                .get(node.key.as_str())
                .map(|node_index| &tree.nodes[*node_index]),
            _ => None,
        };
        ops.extend(classify_node(before_node, node, after, recreations));
    }
    ops
}

fn classify_node(
    before: Option<&ViewNode>,
    node: &ViewNode,
    after: &ViewTree,
    recreations: &[String],
) -> Vec<DiffOp> {
    let Some(before) = before else {
        return vec![DiffOp::CreateNode { node: node.clone() }];
    };
    if recreations.iter().any(|key| key == &node.key) {
        return vec![DiffOp::RecreateSubtree {
            key: node.key.clone(),
            nodes: subtree_nodes(after, &node.key),
        }];
    }
    if before.widget != node.widget {
        return vec![DiffOp::UpdateNode {
            key: node.key.clone(),
            widget: node.widget.clone(),
        }];
    }
    Vec::new()
}

fn arrangement_ops(
    before: Option<&ViewTree>,
    before_index: Option<&BTreeMap<&str, usize>>,
    after: &ViewTree,
    recreations: &[String],
) -> Vec<DiffOp> {
    let mut ops = Vec::new();
    for parent in &after.nodes {
        let child_keys = direct_child_keys(after, &parent.key);
        if child_keys.is_empty() || in_recreated_subtree(after, &parent.key, recreations) {
            continue;
        }
        if arrangement_needed(before, before_index, &parent.key, &child_keys, recreations) {
            ops.push(DiffOp::ArrangeChildren {
                parent: parent.key.clone(),
                child_keys,
            });
        }
    }
    ops
}

fn arrangement_needed(
    before: Option<&ViewTree>,
    before_index: Option<&BTreeMap<&str, usize>>,
    parent: &str,
    after_children: &[String],
    recreations: &[String],
) -> bool {
    let (Some(before), Some(index)) = (before, before_index) else {
        return true;
    };
    if !index.contains_key(parent) {
        return true;
    }
    if direct_child_keys(before, parent) != after_children {
        return true;
    }
    after_children
        .iter()
        .any(|child| recreations.iter().any(|recreated| recreated == child))
}

fn parent_of<'a>(tree: &'a ViewTree, key: &str) -> Option<&'a str> {
    tree.nodes
        .iter()
        .find(|node| node.key == key)
        .and_then(|node| node.parent.as_deref())
}

fn is_ancestor(tree: &ViewTree, ancestor: &str, key: &str) -> bool {
    let mut current = key;
    while let Some(parent) = parent_of(tree, current) {
        if parent == ancestor {
            return true;
        }
        current = parent;
    }
    false
}

fn subtree_nodes(tree: &ViewTree, root: &str) -> Vec<ViewNode> {
    tree.nodes
        .iter()
        .filter(|node| node.key == root || is_ancestor(tree, root, &node.key))
        .cloned()
        .collect()
}

fn direct_child_keys(tree: &ViewTree, parent: &str) -> Vec<String> {
    tree.nodes
        .iter()
        .filter(|node| node.parent.as_deref() == Some(parent))
        .map(|node| node.key.clone())
        .collect()
}

fn has_recreation_ancestor(tree: &ViewTree, key: &str, recreations: &[String]) -> bool {
    recreations
        .iter()
        .any(|ancestor| ancestor != key && is_ancestor(tree, ancestor, key))
}

fn in_recreated_subtree(tree: &ViewTree, key: &str, recreations: &[String]) -> bool {
    recreations
        .iter()
        .any(|ancestor| ancestor == key || is_ancestor(tree, ancestor, key))
}
