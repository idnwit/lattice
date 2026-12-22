#![doc = include_str!("../README.md")]

mod bounds;
mod cell;
mod codec;
mod diff;
mod error;
mod surface;
mod types;
mod unicode;
mod unicode_tables;
mod validate;
mod widgets;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v1;

pub use bounds::{
    MAX_CELL_BYTES, MAX_HOST_VIEW_KIND_BYTES, MAX_HOST_VIEW_PAYLOAD_BYTES, MAX_LINES,
    MAX_NODE_KEY_BYTES, MAX_RUN_TEXT_BYTES, MAX_TERMINAL_COLS, MAX_TERMINAL_FONT_SIZE,
    MAX_TERMINAL_ROWS, MAX_TEXT_BYTES, MAX_TREE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES,
    MAX_WIDGET_PROP_BYTES, MIN_TERMINAL_FONT_SIZE,
};
pub use cell::{CELL_MODEL_UNICODE_VERSION, Cell, cells, monospace_width};
pub use codec::{TreeDecode, decode_tree, encode_tree};
pub use diff::{DiffOp, DiffPlan, diff_trees};
pub use error::ViewTreeError;
pub use surface::{Surface, SurfacePartition, UnknownSurface, partition_surfaces, surface_of};
pub use types::{
    CellRange, CursorShape, HostView, Line, Run, TerminalCursor, Tone, TreeRowKind, ViewNode,
    ViewTree, Widget,
};
pub use validate::validate_tree;
