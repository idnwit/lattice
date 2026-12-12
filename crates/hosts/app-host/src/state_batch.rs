//! v1 full-state sync batch construction.

use lattice_sync_state::{Batch, DeltaOp, Node, Op, Path};

/// Builds the single wholesale root replacement batch required by WH-10.
pub(crate) fn root_set_batch(node: Node) -> Batch {
    Batch::new(vec![DeltaOp::new(Path::root(), Op::Set(node))])
}
