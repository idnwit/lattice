/// Most nodes in one tree.
pub const MAX_TREE_NODES: usize = 256;
/// Deepest parent chain in one tree, with the root at depth 1.
pub const MAX_TREE_DEPTH: usize = 16;
/// Largest serialized tree in bytes.
pub const MAX_TREE_BYTES: usize = 64 * 1024;
/// Largest node key in bytes.
pub const MAX_NODE_KEY_BYTES: usize = 64;
/// Largest `text` widget content string in bytes.
pub const MAX_TEXT_BYTES: usize = 8192;
/// Largest non-`text` widget property string in bytes.
pub const MAX_WIDGET_PROP_BYTES: usize = 256;
