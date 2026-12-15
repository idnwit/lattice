use crate::bounds::MAX_TREE_BYTES;
use crate::error::ViewTreeError;
use crate::types::ViewTree;
use crate::validate::validate_tree;

/// Result of the two-phase view-tree wire boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeDecode {
    /// A canonical, structurally valid version-0 or version-1 tree.
    Accepted(ViewTree),
    /// A canonically encoded but unaccepted vocabulary version.
    ///
    /// The host clears its reconciliation baseline and renders its
    /// non-interactive outside-the-tree placeholder.
    Incompatible {
        /// Version declared by the canonical prefix.
        vocabulary_version: u32,
    },
    /// Malformed bytes or an accepted-version tree failing canonical decode or
    /// validation. The host preserves its prior accepted baseline.
    Malformed(ViewTreeError),
}

/// Canonical postcard encoding of one tree.
///
/// The value is serialized as-is; use [`crate::validate_tree`] or
/// [`decode_tree`] for acceptance decisions.
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_tree(tree: &ViewTree) -> Vec<u8> {
    postcard::to_allocvec(tree).expect("serializing to a Vec is infallible")
}

/// Decodes one tree through the vocabulary-version gate.
///
/// Bytes over [`MAX_TREE_BYTES`] are malformed. The canonical `u32` version
/// prefix is decoded before any node payload. The v1 host accepts versions `0`
/// and `1`; unsupported versions are incompatible without interpreting the
/// remaining bytes. Accepted versions receive a complete canonical decode and
/// validation. A version-0 tree carrying a v1 tag is malformed.
pub fn decode_tree(bytes: &[u8]) -> TreeDecode {
    if bytes.len() > MAX_TREE_BYTES {
        return TreeDecode::Malformed(ViewTreeError::Bound { what: "tree-bytes" });
    }
    let version = match decode_version_prefix(bytes) {
        Ok(version) => version,
        Err(error) => return TreeDecode::Malformed(error),
    };
    if !matches!(version, 0 | 1) {
        return TreeDecode::Incompatible {
            vocabulary_version: version,
        };
    }
    match decode_accepted(bytes) {
        Ok(tree) => TreeDecode::Accepted(tree),
        Err(error) => TreeDecode::Malformed(error),
    }
}

fn decode_version_prefix(bytes: &[u8]) -> Result<u32, ViewTreeError> {
    let (version, rest) =
        postcard::take_from_bytes::<u32>(bytes).map_err(|_| ViewTreeError::Decode)?;
    let used = bytes.len() - rest.len();
    let canonical = encode_u32(version);
    if bytes.get(..used) != Some(canonical.as_slice()) {
        return Err(ViewTreeError::Decode);
    }
    Ok(version)
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization of u32 into an in-memory Vec is infallible"
)]
fn encode_u32(version: u32) -> Vec<u8> {
    postcard::to_allocvec(&version).expect("serializing u32 is infallible")
}

fn decode_accepted(bytes: &[u8]) -> Result<ViewTree, ViewTreeError> {
    let tree: ViewTree = postcard::from_bytes(bytes).map_err(|_| ViewTreeError::Decode)?;
    if encode_tree(&tree) != bytes {
        return Err(ViewTreeError::Decode);
    }
    validate_tree(&tree)?;
    Ok(tree)
}
