use std::collections::BTreeMap;

use crate::bounds::{MAX_NODE_KEY_BYTES, MAX_TREE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES};
use crate::codec::encode_tree;
use crate::error::ViewTreeError;
use crate::types::{ViewTree, Widget};
use crate::widgets::validate_widget;

/// Validates the complete structural invariant of one tree.
///
/// This is structural validation only. Vocabulary acceptance is the separate
/// two-phase gate in [`crate::decode_tree`], so a structurally valid tree with
/// an unsupported version is incompatible rather than malformed. A version-0
/// tree containing a version-1 widget or tone tag is malformed per VE-36.
///
/// # Errors
///
/// Returns the first structural, vocabulary-tag, or bound violation.
pub fn validate_tree(tree: &ViewTree) -> Result<(), ViewTreeError> {
    if tree.nodes.len() > MAX_TREE_NODES {
        return Err(ViewTreeError::Bound { what: "tree-nodes" });
    }
    validate_shape(tree)?;
    validate_widgets(tree)?;
    if encode_tree(tree).len() > MAX_TREE_BYTES {
        return Err(ViewTreeError::Bound { what: "tree-bytes" });
    }
    Ok(())
}

fn validate_shape(tree: &ViewTree) -> Result<(), ViewTreeError> {
    let mut earlier = BTreeMap::new();
    let mut depths = Vec::with_capacity(tree.nodes.len());
    let mut roots = 0_usize;
    for (index, node) in tree.nodes.iter().enumerate() {
        validate_key(&node.key)?;
        if earlier.contains_key(node.key.as_str()) {
            return Err(ViewTreeError::DuplicateKey);
        }
        let depth = parent_depth(tree, node.parent.as_deref(), &earlier, &depths)?;
        if depth > MAX_TREE_DEPTH {
            return Err(ViewTreeError::Depth);
        }
        roots += usize::from(node.parent.is_none());
        depths.push(depth);
        earlier.insert(node.key.as_str(), index);
    }
    if roots != 1 {
        return Err(ViewTreeError::RootCount);
    }
    Ok(())
}

fn validate_key(key: &str) -> Result<(), ViewTreeError> {
    if key.is_empty() {
        return Err(ViewTreeError::EmptyKey);
    }
    if key.len() > MAX_NODE_KEY_BYTES {
        return Err(ViewTreeError::Bound { what: "key-bytes" });
    }
    Ok(())
}

fn parent_depth(
    tree: &ViewTree,
    parent: Option<&str>,
    earlier: &BTreeMap<&str, usize>,
    depths: &[usize],
) -> Result<usize, ViewTreeError> {
    let Some(parent_key) = parent else {
        return Ok(1);
    };
    let parent_index = earlier
        .get(parent_key)
        .copied()
        .ok_or(ViewTreeError::ParentOrder)?;
    if !is_container(&tree.nodes[parent_index].widget) {
        return Err(ViewTreeError::ParentNotContainer);
    }
    depths
        .get(parent_index)
        .map(|depth| depth + 1)
        .ok_or(ViewTreeError::Decode)
}

fn validate_widgets(tree: &ViewTree) -> Result<(), ViewTreeError> {
    for node in &tree.nodes {
        validate_widget(&node.widget, tree.vocabulary_version)?;
    }
    Ok(())
}

fn is_container(widget: &Widget) -> bool {
    matches!(widget, Widget::Column { .. } | Widget::Row { .. })
}
