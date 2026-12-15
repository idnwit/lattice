use crate::error::ViewTreeError;
use crate::types::{ViewNode, ViewTree};
use crate::validate::validate_tree;

/// Structural surface identity of one node.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Surface {
    /// Nodes outside every direct `@ext/` root child.
    Main,
    /// Subtree rooted at direct child `@ext/tools`.
    Tools,
    /// Subtree rooted at direct child `@ext/workerpanel`.
    WorkerPanel,
    /// Subtree rooted at direct child `@ext/statusbar`.
    StatusBar,
    /// Subtree rooted at direct child `@ext/tray`.
    Tray,
    /// Unknown direct extension root key, including its `@ext/` prefix.
    UnknownExtension(String),
}

impl Surface {
    /// Whether this surface has no rendering location in the v1 registry.
    pub fn renders_nowhere(&self) -> bool {
        matches!(self, Self::UnknownExtension(_))
    }
}

/// Members of one unknown extension surface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnknownSurface {
    /// Direct root-child key, including its `@ext/` prefix.
    pub key: String,
    /// Keys of the direct root and every descendant, in tree order.
    pub node_keys: Vec<String>,
}

/// Complete structural partition of one valid tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SurfacePartition {
    /// Main-surface node keys in tree order.
    pub main: Vec<String>,
    /// Tools-surface node keys in tree order.
    pub tools: Vec<String>,
    /// Worker-panel-surface node keys in tree order.
    pub workerpanel: Vec<String>,
    /// Status-bar-surface node keys in tree order.
    pub statusbar: Vec<String>,
    /// Tray-surface node keys in tree order.
    pub tray: Vec<String>,
    /// Distinct unknown extension surfaces in first-root tree order.
    pub unknown: Vec<UnknownSurface>,
}

/// Returns the structural surface of `key`, or `None` when absent.
///
/// The tree is validated first because surface membership is defined only
/// for a valid instance tree. The tree must be a version-0 or version-1 tree
/// previously accepted through [`crate::decode_tree`]. Validation enforces
/// the version-0 subset rule (VE-36); the acceptance range belongs to the
/// decode boundary.
///
/// # Errors
///
/// Returns the tree validation error.
pub fn surface_of(tree: &ViewTree, key: &str) -> Result<Option<Surface>, ViewTreeError> {
    validate_tree(tree)?;
    if find_node(tree, key).is_none() {
        return Ok(None);
    }
    Ok(Some(surface_unchecked(tree, key)))
}

/// Partitions every node of a valid tree into exactly one surface.
///
/// Unknown extension surfaces remain distinct and render nowhere. Widget kind
/// never participates in membership. The tree must be a version-0 or
/// version-1 tree previously accepted through [`crate::decode_tree`].
/// Validation enforces the version-0 subset rule (VE-36); the acceptance
/// range belongs to the decode boundary.
///
/// # Errors
///
/// Returns the tree validation error.
pub fn partition_surfaces(tree: &ViewTree) -> Result<SurfacePartition, ViewTreeError> {
    validate_tree(tree)?;
    let mut partition = SurfacePartition::default();
    for node in &tree.nodes {
        add_node(
            &mut partition,
            surface_unchecked(tree, &node.key),
            &node.key,
        );
    }
    Ok(partition)
}

fn add_node(partition: &mut SurfacePartition, surface: Surface, key: &str) {
    match surface {
        Surface::Main => partition.main.push(key.to_owned()),
        Surface::Tools => partition.tools.push(key.to_owned()),
        Surface::WorkerPanel => partition.workerpanel.push(key.to_owned()),
        Surface::StatusBar => partition.statusbar.push(key.to_owned()),
        Surface::Tray => partition.tray.push(key.to_owned()),
        Surface::UnknownExtension(surface_key) => add_unknown(partition, surface_key, key),
    }
}

fn add_unknown(partition: &mut SurfacePartition, surface_key: String, key: &str) {
    if let Some(surface) = partition
        .unknown
        .iter_mut()
        .find(|surface| surface.key == surface_key)
    {
        surface.node_keys.push(key.to_owned());
        return;
    }
    partition.unknown.push(UnknownSurface {
        key: surface_key,
        node_keys: vec![key.to_owned()],
    });
}

fn surface_unchecked(tree: &ViewTree, key: &str) -> Surface {
    let Some(direct) = direct_root_child(tree, key) else {
        return Surface::Main;
    };
    match direct {
        "@ext/tools" => Surface::Tools,
        "@ext/workerpanel" => Surface::WorkerPanel,
        "@ext/statusbar" => Surface::StatusBar,
        "@ext/tray" => Surface::Tray,
        _ if direct.starts_with("@ext/") => Surface::UnknownExtension(direct.to_owned()),
        _ => Surface::Main,
    }
}

fn direct_root_child<'a>(tree: &'a ViewTree, key: &str) -> Option<&'a str> {
    let mut current = find_node(tree, key)?;
    loop {
        let parent_key = current.parent.as_deref()?;
        let parent = find_node(tree, parent_key)?;
        if parent.parent.is_none() {
            return Some(current.key.as_str());
        }
        current = parent;
    }
}

fn find_node<'a>(tree: &'a ViewTree, key: &str) -> Option<&'a ViewNode> {
    tree.nodes.iter().find(|node| node.key == key)
}
