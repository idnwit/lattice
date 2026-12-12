use serde::{Deserialize, Serialize};

use crate::node::Node;
use crate::path::Path;

/// One typed delta op (SP-81 variant order).
///
/// The op applies at the node its path targets; string offsets and lengths
/// are byte counts, list indices positions after earlier ops in the batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Op {
    /// Replace the target node wholesale with a complete subtree (SP-45).
    Set(Node),
    /// String op: insert `text` at byte offset `at`.
    InsertText {
        /// Byte offset, on a UTF-8 char boundary.
        at: u32,
        /// Inserted text.
        text: String,
    },
    /// String op: delete `len` bytes starting at byte offset `at`.
    DeleteText {
        /// Byte offset, on a UTF-8 char boundary.
        at: u32,
        /// Byte count; the end must lie on a UTF-8 char boundary.
        len: u32,
    },
    /// List op: insert `node` before position `idx`.
    ListInsert {
        /// Insert position, `len` means append.
        idx: u32,
        /// Inserted subtree.
        node: Node,
    },
    /// List op: remove the element at `idx`.
    ListRemove {
        /// Remove position.
        idx: u32,
    },
    /// List op: replace the element at `idx` wholesale.
    ListSet {
        /// Replace position.
        idx: u32,
        /// Replacement subtree.
        node: Node,
    },
    /// Map op: set `key` to `node`, replacing any present value.
    MapSet {
        /// Dynamic key.
        key: String,
        /// Replacement subtree.
        node: Node,
    },
    /// Map op: remove `key`, which must be present.
    MapRemove {
        /// Dynamic key.
        key: String,
    },
    /// Object op: set schema field `field` to `node`.
    ObjectSet {
        /// Fixed schema field.
        field: String,
        /// Replacement subtree of the schema-fixed type.
        node: Node,
    },
    /// Object op: clear optional schema field `field` (SP-48).
    ObjectClear {
        /// Fixed schema field.
        field: String,
    },
    /// Domain op: apply the opaque patch to the target domain node.
    DomainPatch {
        /// Patch encoding defined by the domain type's owner (SP-40).
        payload: Vec<u8>,
    },
}

impl Op {
    /// Convenience constructor for [`Op::MapSet`].
    pub fn map_set(key: &str, node: Node) -> Self {
        Self::MapSet {
            key: key.to_owned(),
            node,
        }
    }
}

/// One delta op: a path from the tree root plus one typed op (SP-19, SP-82).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeltaOp {
    /// Path to the target node; empty targets the root.
    pub path: Path,
    /// The typed op invoked at the target node.
    pub op: Op,
}

impl DeltaOp {
    /// Pairs `path` with `op`; validation happens at the apply boundary.
    pub fn new(path: Path, op: Op) -> Self {
        Self { path, op }
    }
}

/// An ordered op batch; applies atomically in order (SP-2, SP-26).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    ops: Vec<DeltaOp>,
}

impl Batch {
    /// Wraps `ops` without validating; an empty batch is invalid on the
    /// wire and at apply (SP-44).
    pub fn new(ops: Vec<DeltaOp>) -> Self {
        Self { ops }
    }

    /// The ordered ops.
    pub fn ops(&self) -> &[DeltaOp] {
        &self.ops
    }
}
