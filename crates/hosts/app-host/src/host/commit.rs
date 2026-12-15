//! Shared 1.1.0 state-delta batch construction and validation (WH-51,
//! WH-52).

use lattice_sync_state::{
    Batch, Node, Registry, apply_batch, decode_batch, decode_node, encode_node,
};

use crate::error::AppHostError;
use crate::state_batch::root_set_batch;

/// Builds the commit batch for a changed validated state: the wholesale root
/// set when `state-delta` returned zero bytes (WH-10, WH-12), otherwise the
/// decoded batch only when it transforms the last committed tree exactly
/// into `state_bytes` (WH-52).
pub(crate) fn state_batch(
    committed_state: &[u8],
    state_bytes: &[u8],
    node: Node,
    delta: &[u8],
    registry: &Registry,
) -> Result<Batch, AppHostError> {
    if delta.is_empty() {
        return Ok(root_set_batch(node));
    }
    let batch = decode_batch(delta, registry).map_err(|_| AppHostError::InvalidStateDelta)?;
    let mut committed =
        decode_node(committed_state, registry).map_err(AppHostError::InvalidStateEncoding)?;
    apply_batch(&mut committed, &batch, registry).map_err(|_| AppHostError::InvalidStateDelta)?;
    if encode_node(&committed) != state_bytes {
        return Err(AppHostError::InvalidStateDelta);
    }
    Ok(batch)
}
