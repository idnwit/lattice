use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::SyncStateError;
use crate::node::Node;
use crate::op::Batch;
use crate::schema::Registry;
use crate::validate::{validate_batch, validate_tree};

/// Canonical postcard encoding of a state tree (SP-52): sorted map keys,
/// canonical numbers.
pub fn encode_node(node: &Node) -> Vec<u8> {
    encode_canonical(node)
}

/// Canonical postcard encoding of an op batch.
pub fn encode_batch(batch: &Batch) -> Vec<u8> {
    encode_canonical(batch)
}

#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
fn encode_canonical<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("serializing to a Vec is infallible")
}

/// Decodes and validates a canonical state tree encoding.
///
/// Canonicality is enforced by re-encoding and comparing bytes, rejecting
/// unsorted map entries, non-minimal varints, and trailing bytes.
///
/// # Errors
///
/// [`SyncStateError::Decode`] for malformed or non-canonical bytes, or a
/// validation corruption variant.
pub fn decode_node(bytes: &[u8], registry: &Registry) -> Result<Node, SyncStateError> {
    let node: Node = decode_canonical::<Node>(bytes)?;
    validate_tree(&node, registry)?;
    Ok(node)
}

/// Decodes and validates a canonical batch encoding.
///
/// Embedded node payloads are validated against `registry` at this
/// boundary (SP-25): a batch carrying an invalid subtree never reaches
/// the apply step.
///
/// # Errors
///
/// [`SyncStateError::Decode`] for malformed or non-canonical bytes, or a
/// validation corruption variant.
pub fn decode_batch(bytes: &[u8], registry: &Registry) -> Result<Batch, SyncStateError> {
    let batch = decode_canonical::<Batch>(bytes)?;
    validate_batch(&batch, registry)?;
    Ok(batch)
}

fn decode_canonical<T: DeserializeOwned + Serialize>(bytes: &[u8]) -> Result<T, SyncStateError> {
    let value: T = postcard::from_bytes(bytes).map_err(|_| SyncStateError::Decode)?;
    if encode_canonical(&value) != bytes {
        return Err(SyncStateError::Decode);
    }
    Ok(value)
}
