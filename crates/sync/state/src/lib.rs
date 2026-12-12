#![doc = include_str!("../README.md")]

mod apply;
mod bounds;
mod codec;
mod error;
mod node;
mod number;
mod op;
mod path;
mod schema;
mod validate;

#[cfg(test)]
mod tests;

pub use apply::apply_batch;
pub use bounds::{
    MAX_BATCH_OPS, MAX_KEY_BYTES, MAX_LIST_LEN, MAX_MAP_LEN, MAX_NODE_DEPTH, MAX_NODES,
    MAX_PATH_BYTES, MAX_PATH_DEPTH, MAX_STRING_BYTES, MAX_TYPE_NAME_BYTES,
};
pub use codec::{decode_batch, decode_node, encode_batch, encode_node};
pub use error::SyncStateError;
pub use node::{DomainNode, Node, NodeKind, ObjectNode};
pub use number::Number;
pub use op::{Batch, DeltaOp, Op};
pub use path::{Path, Segment};
pub use schema::{DomainType, FieldType, ObjectSchema, Registry, StreamValidator};
pub use validate::{validate_batch, validate_node, validate_path, validate_tree};
