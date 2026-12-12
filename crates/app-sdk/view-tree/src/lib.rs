#![doc = include_str!("../README.md")]

mod bounds;
mod codec;
mod diff;
mod error;
mod surface;
mod types;
mod validate;

#[cfg(test)]
mod tests;

pub use bounds::{
    MAX_NODE_KEY_BYTES, MAX_TEXT_BYTES, MAX_TREE_BYTES, MAX_TREE_DEPTH, MAX_TREE_NODES,
    MAX_WIDGET_PROP_BYTES,
};
pub use codec::{TreeDecode, decode_tree, encode_tree};
pub use diff::{DiffOp, DiffPlan, diff_trees};
pub use error::ViewTreeError;
pub use surface::{Surface, SurfacePartition, UnknownSurface, partition_surfaces, surface_of};
pub use types::{Tone, ViewNode, ViewTree, Widget};
pub use validate::validate_tree;
