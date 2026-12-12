use crate::bounds::{MAX_LIST_LEN, MAX_MAP_LEN, MAX_STRING_BYTES};
use crate::error::SyncStateError;
use crate::node::{Node, NodeKind};
use crate::op::{Batch, DeltaOp, Op};
use crate::path::Segment;
use crate::schema::{FieldType, Registry};
use crate::validate::{validate_batch, validate_node, validate_tree};

/// Applies `batch` to `state` atomically: pure, ordered, all-or-nothing
/// (SP-2, SP-3, SP-26).
///
/// The batch first applies to a clone of the state; only a fully valid
/// batch commits, so a corrupt op never partially applies (INV-SP-3).
/// The complete resulting tree is validated before commit (SP-93, SP-116):
/// per-op checks alone cannot see aggregate growth across ops, and
/// construction of in-memory state is unchecked, so this final pass also
/// rejects any batch that would leave a pre-existing invalid subtree in
/// place. Intermediate states inside the batch never validate (SP-116).
///
/// # Errors
///
/// Corruption variants of [`SyncStateError`]; the receiver desyncs.
pub fn apply_batch(
    state: &mut Node,
    batch: &Batch,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    validate_batch(batch, registry)?;
    let mut scratch = state.clone();
    for delta in batch.ops() {
        apply_delta(&mut scratch, delta, registry)?;
    }
    validate_tree(&scratch, registry)?;
    *state = scratch;
    Ok(())
}

fn apply_delta(
    state: &mut Node,
    delta: &DeltaOp,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    apply_at(state, delta.path.segments(), &delta.op, None, registry)
}

/// Applies `op` at the node `segments` resolves to; `expected` is the
/// schema-fixed kind of the position `node` occupies, when any.
fn apply_at(
    node: &mut Node,
    segments: &[Segment],
    op: &Op,
    expected: Option<NodeKind>,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Some((first, rest)) = segments.split_first() else {
        return apply_op_at(node, op, expected, registry);
    };
    match (node, first) {
        (Node::Map(map), Segment::Key(key)) => {
            let child = map.get_mut(key).ok_or(SyncStateError::PathUnresolved)?;
            apply_at(child, rest, op, None, registry)
        }
        (Node::List(items), Segment::Index(idx)) => {
            let child = items
                .get_mut(usize::try_from(*idx).unwrap_or(usize::MAX))
                .ok_or(SyncStateError::PathUnresolved)?;
            apply_at(child, rest, op, None, registry)
        }
        (Node::Object(object), Segment::Key(field)) => {
            let schema = registry
                .object(&object.type_name)
                .ok_or(SyncStateError::UnknownObjectType)?;
            let field_type = schema.field(field).ok_or(SyncStateError::UnknownField)?;
            let child = object
                .fields
                .get_mut(field)
                .ok_or(SyncStateError::PathUnresolved)?;
            apply_at(child, rest, op, Some(field_type.kind()), registry)
        }
        (Node::Map(_), Segment::Index(_))
        | (Node::List(_), Segment::Key(_))
        | (Node::Object(_), Segment::Index(_))
        | (Node::Null | Node::Bool(_) | Node::Number(_) | Node::String(_) | Node::Domain(_), _) => {
            Err(SyncStateError::TypeMismatch)
        }
    }
}

fn apply_op_at(
    node: &mut Node,
    op: &Op,
    expected: Option<NodeKind>,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    match op {
        Op::Set(value) => apply_set(node, value, expected, registry),
        Op::InsertText { at, text } => apply_insert_text(node, *at, text),
        Op::DeleteText { at, len } => apply_delete_text(node, *at, *len),
        Op::ListInsert { idx, node: value } => apply_list_insert(node, *idx, value, registry),
        Op::ListRemove { idx } => apply_list_remove(node, *idx),
        Op::ListSet { idx, node: value } => apply_list_set(node, *idx, value, registry),
        Op::MapSet { key, node: value } => apply_map_set(node, key, value, registry),
        Op::MapRemove { key } => apply_map_remove(node, key),
        Op::ObjectSet { field, node: value } => apply_object_set(node, field, value, registry),
        Op::ObjectClear { field } => apply_object_clear(node, field, registry),
        Op::DomainPatch { payload } => apply_domain_patch(node, payload, registry),
    }
}

fn apply_set(
    node: &mut Node,
    value: &Node,
    expected: Option<NodeKind>,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    validate_node(value, registry)?;
    if let Some(kind) = expected
        && value.kind() != kind
    {
        return Err(SyncStateError::TypeMismatch);
    }
    *node = value.clone();
    Ok(())
}

fn apply_insert_text(node: &mut Node, at: u32, text: &str) -> Result<(), SyncStateError> {
    let Node::String(current) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let at = usize::try_from(at).unwrap_or(usize::MAX);
    if at > current.len() || !current.is_char_boundary(at) {
        return Err(SyncStateError::BadStringOffset);
    }
    if current.len().saturating_add(text.len()) > MAX_STRING_BYTES {
        return Err(SyncStateError::Bound { what: "string" });
    }
    current.insert_str(at, text);
    Ok(())
}

fn apply_delete_text(node: &mut Node, at: u32, len: u32) -> Result<(), SyncStateError> {
    let Node::String(current) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let at = usize::try_from(at).unwrap_or(usize::MAX);
    let end = usize::try_from(len)
        .ok()
        .and_then(|len| at.checked_add(len))
        .unwrap_or(usize::MAX);
    if end > current.len() || !current.is_char_boundary(at) || !current.is_char_boundary(end) {
        return Err(SyncStateError::BadStringOffset);
    }
    current.replace_range(at..end, "");
    Ok(())
}

fn apply_list_insert(
    node: &mut Node,
    idx: u32,
    value: &Node,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::List(items) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    validate_node(value, registry)?;
    let idx = usize::try_from(idx).unwrap_or(usize::MAX);
    if idx > items.len() {
        return Err(SyncStateError::ListOutOfRange);
    }
    if items.len() >= MAX_LIST_LEN {
        return Err(SyncStateError::Bound { what: "list" });
    }
    items.insert(idx, value.clone());
    Ok(())
}

fn apply_list_remove(node: &mut Node, idx: u32) -> Result<(), SyncStateError> {
    let Node::List(items) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let idx = usize::try_from(idx).unwrap_or(usize::MAX);
    if idx >= items.len() {
        return Err(SyncStateError::ListOutOfRange);
    }
    items.remove(idx);
    Ok(())
}

fn apply_list_set(
    node: &mut Node,
    idx: u32,
    value: &Node,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::List(items) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    validate_node(value, registry)?;
    let idx = usize::try_from(idx).unwrap_or(usize::MAX);
    if idx >= items.len() {
        return Err(SyncStateError::ListOutOfRange);
    }
    items[idx] = value.clone();
    Ok(())
}

fn apply_map_set(
    node: &mut Node,
    key: &str,
    value: &Node,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::Map(map) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    validate_node(value, registry)?;
    if !map.contains_key(key) && map.len() >= MAX_MAP_LEN {
        return Err(SyncStateError::Bound { what: "map" });
    }
    map.insert(key.to_owned(), value.clone());
    Ok(())
}

fn apply_map_remove(node: &mut Node, key: &str) -> Result<(), SyncStateError> {
    let Node::Map(map) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    if map.remove(key).is_none() {
        return Err(SyncStateError::AbsentKey);
    }
    Ok(())
}

fn apply_object_set(
    node: &mut Node,
    field: &str,
    value: &Node,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::Object(object) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let schema = registry
        .object(&object.type_name)
        .ok_or(SyncStateError::UnknownObjectType)?;
    let field_type = schema.field(field).ok_or(SyncStateError::UnknownField)?;
    validate_node(value, registry)?;
    if value.kind() != field_type.kind() {
        return Err(SyncStateError::TypeMismatch);
    }
    object.fields.insert(field.to_owned(), value.clone());
    Ok(())
}

fn apply_object_clear(
    node: &mut Node,
    field: &str,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::Object(object) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let schema = registry
        .object(&object.type_name)
        .ok_or(SyncStateError::UnknownObjectType)?;
    let field_type = schema.field(field).ok_or(SyncStateError::UnknownField)?;
    if matches!(field_type, FieldType::Required(_)) || !object.fields.contains_key(field) {
        return Err(SyncStateError::RequiredField);
    }
    object.fields.remove(field);
    Ok(())
}

fn apply_domain_patch(
    node: &mut Node,
    payload: &[u8],
    registry: &Registry,
) -> Result<(), SyncStateError> {
    let Node::Domain(domain) = node else {
        return Err(SyncStateError::TypeMismatch);
    };
    let dtype = registry
        .domain(&domain.type_name, domain.version)
        .ok_or(SyncStateError::UnknownDomainType)?;
    let next = dtype
        .apply_patch(&domain.payload, payload)
        .filter(|next| dtype.validate(next))
        .ok_or(SyncStateError::InvalidDomainPayload)?;
    domain.payload = next;
    Ok(())
}
