//! The canonical delta batch between two committed terminal states.

use std::collections::BTreeMap;

use lattice_sync_state::{Batch, DeltaOp, Node, ObjectNode, Op, Path, Segment, encode_batch};
use lattice_terminal_grid::{GridPatch, diff_snapshots, encode_patch_v2, encode_snapshot};

use crate::state::{
    SCROLLBACK_META_TYPE_NAME, TerminalState, encode_terminal_state, number_node, widths_node,
};

/// Encodes a minimal [`Batch`] transforming `prev` into `curr`, or empty bytes
/// when no change occurred or a wholesale root set is smaller.
pub(crate) fn encode_state_delta(
    prev: &TerminalState,
    curr: &TerminalState,
    screen_patch: Option<&GridPatch>,
) -> Vec<u8> {
    let mut ops = Vec::new();
    if prev.snapshot() != curr.snapshot() {
        let owned_patch;
        let patch = if let Some(patch) = screen_patch {
            Some(patch)
        } else {
            owned_patch = diff_snapshots(prev.snapshot(), curr.snapshot());
            owned_patch.as_ref()
        };
        if let Some(patch) = patch {
            let prev_snap_bytes = encode_snapshot(prev.snapshot());
            ops.push(DeltaOp::new(
                Path::new(vec![Segment::key("screen")]),
                Op::DomainPatch {
                    payload: encode_patch_v2(&prev_snap_bytes, patch),
                },
            ));
        }
    }
    if prev.title() != curr.title() {
        ops.push(DeltaOp::new(
            Path::root(),
            Op::ObjectSet {
                field: "title".to_owned(),
                node: Node::string(curr.title()),
            },
        ));
    }
    if prev.mouse_mode() != curr.mouse_mode() {
        ops.push(DeltaOp::new(
            Path::root(),
            Op::ObjectSet {
                field: "mouse_mode".to_owned(),
                node: Node::string(curr.mouse_mode()),
            },
        ));
    }
    append_screen_flag_ops(prev, curr, &mut ops);
    append_scrollback_meta_ops(prev, curr, &mut ops);
    if ops.is_empty() {
        return Vec::new();
    }
    let encoded = encode_batch(&Batch::new(ops));
    if encoded.len() >= encode_terminal_state(curr).len() {
        Vec::new()
    } else {
        encoded
    }
}

fn append_screen_flag_ops(prev: &TerminalState, curr: &TerminalState, ops: &mut Vec<DeltaOp>) {
    let mut set = |field: &str, node: Node| {
        let field = field.to_owned();
        ops.push(DeltaOp::new(Path::root(), Op::ObjectSet { field, node }));
    };
    if prev.alternate_screen() != curr.alternate_screen() {
        set("alternate_screen", Node::Bool(curr.alternate_screen()));
    }
    if prev.wrap_widths() != curr.wrap_widths() {
        set("wrap_widths", widths_node(curr.wrap_widths()));
    }
    if prev.clipboard_seq() != curr.clipboard_seq() {
        set("clipboard_seq", number_node(curr.clipboard_seq()));
    }
}

fn append_scrollback_meta_ops(prev: &TerminalState, curr: &TerminalState, ops: &mut Vec<DeltaOp>) {
    let epoch_changed = prev.epoch() != curr.epoch();
    let oldest_changed = prev.oldest_seq() != curr.oldest_seq();
    let next_changed = prev.next_seq() != curr.next_seq();
    let changed_count =
        usize::from(epoch_changed) + usize::from(oldest_changed) + usize::from(next_changed);
    if changed_count == 0 {
        return;
    }
    if changed_count == 3 {
        let mut meta = BTreeMap::new();
        meta.insert("epoch".to_owned(), number_node(curr.epoch()));
        meta.insert("oldest_seq".to_owned(), number_node(curr.oldest_seq()));
        meta.insert("next_seq".to_owned(), number_node(curr.next_seq()));
        ops.push(DeltaOp::new(
            Path::root(),
            Op::ObjectSet {
                field: "scrollback_meta".to_owned(),
                node: Node::Object(ObjectNode {
                    type_name: SCROLLBACK_META_TYPE_NAME.to_owned(),
                    fields: meta,
                }),
            },
        ));
        return;
    }
    let meta_path = Path::new(vec![Segment::key("scrollback_meta")]);
    if epoch_changed {
        ops.push(DeltaOp::new(
            meta_path.clone(),
            Op::ObjectSet {
                field: "epoch".to_owned(),
                node: number_node(curr.epoch()),
            },
        ));
    }
    if oldest_changed {
        ops.push(DeltaOp::new(
            meta_path.clone(),
            Op::ObjectSet {
                field: "oldest_seq".to_owned(),
                node: number_node(curr.oldest_seq()),
            },
        ));
    }
    if next_changed {
        ops.push(DeltaOp::new(
            meta_path,
            Op::ObjectSet {
                field: "next_seq".to_owned(),
                node: number_node(curr.next_seq()),
            },
        ));
    }
}
