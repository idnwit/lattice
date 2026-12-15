/// Most nodes in one tree.
pub const MAX_TREE_NODES: usize = 256;
/// Deepest parent chain in one tree, with the root at depth 1.
pub const MAX_TREE_DEPTH: usize = 16;
/// Largest serialized tree in bytes.
pub const MAX_TREE_BYTES: usize = 2_097_152;
/// Largest node key in bytes.
pub const MAX_NODE_KEY_BYTES: usize = 64;
/// Largest `text` widget content string in bytes.
pub const MAX_TEXT_BYTES: usize = 8192;
/// Largest non-`text` widget property string in bytes.
pub const MAX_WIDGET_PROP_BYTES: usize = 256;
/// Largest terminal widget column count.
pub const MAX_TERMINAL_COLS: u32 = 256;
/// Largest terminal widget row count.
pub const MAX_TERMINAL_ROWS: u32 = 96;
/// Largest UTF-8 bytes of one cell cluster.
pub const MAX_CELL_BYTES: usize = 32;
/// Most lines in one `lines` widget.
pub const MAX_LINES: usize = 4096;
/// Largest run text in bytes.
pub const MAX_RUN_TEXT_BYTES: usize = 8192;
/// Largest host-view kind string in bytes.
pub const MAX_HOST_VIEW_KIND_BYTES: usize = 64;
/// Largest host-view payload in bytes.
pub const MAX_HOST_VIEW_PAYLOAD_BYTES: usize = 65_536;
/// Smallest terminal `font_size` in points.
pub const MIN_TERMINAL_FONT_SIZE: u32 = 8;
/// Largest terminal `font_size` in points.
pub const MAX_TERMINAL_FONT_SIZE: u32 = 32;
