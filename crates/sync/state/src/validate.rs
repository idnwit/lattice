use crate::bounds::{
    MAX_BATCH_OPS, MAX_KEY_BYTES, MAX_LIST_LEN, MAX_MAP_LEN, MAX_NODE_DEPTH, MAX_NODES,
    MAX_PATH_BYTES, MAX_PATH_DEPTH, MAX_STRING_BYTES, MAX_TYPE_NAME_BYTES,
};
use crate::error::SyncStateError;
use crate::node::Node;
use crate::op::{Batch, Op};
use crate::path::{Path, Segment};
use crate::schema::{FieldType, Registry};

/// Validates a node tree structurally: bounds, object schemas, domain
/// snapshots. This is the subtree-level check, safe for embedded op
/// payloads; it never invokes the whole-tree validator (SP-116).
///
/// # Errors
///
/// Corruption variants per SP-41, SP-47, SP-53, and SP-75.
pub fn validate_node(node: &Node, registry: &Registry) -> Result<(), SyncStateError> {
    let mut count = 0_usize;
    validate_node_at(node, registry, 1, &mut count)
}

/// Validates a complete state tree at a root-state boundary: structural
/// validation plus the stream family's whole-tree validator when one is
/// registered (SP-116). The validator runs only here — after snapshot
/// decode and after atomic batch application — never on embedded op
/// payload subtrees, and only on trees that already passed structural
/// validation, so its scan is bounded by the tree bounds (SP-117).
///
/// # Errors
///
/// Corruption variants of [`validate_node`], or
/// [`SyncStateError::StreamSchemaViolation`] when the whole-tree validator
/// rejects the tree.
pub fn validate_tree(node: &Node, registry: &Registry) -> Result<(), SyncStateError> {
    validate_node(node, registry)?;
    if let Some(validator) = registry.stream_validator()
        && !validator.validate(node)
    {
        return Err(SyncStateError::StreamSchemaViolation);
    }
    Ok(())
}

/// Validates one subtree; `depth` counts the root as 1 and `count` the
/// total nodes seen so far, enforcing SP-91 before recursing further so a
/// constructed tree of unbounded depth fails instead of overflowing.
fn validate_node_at(
    node: &Node,
    registry: &Registry,
    depth: usize,
    count: &mut usize,
) -> Result<(), SyncStateError> {
    if depth > MAX_NODE_DEPTH {
        return Err(SyncStateError::Bound { what: "node_depth" });
    }
    *count += 1;
    if *count > MAX_NODES {
        return Err(SyncStateError::Bound { what: "node_count" });
    }
    match node {
        Node::Null | Node::Bool(_) | Node::Number(_) => Ok(()),
        Node::String(text) => validate_bytes(text.len(), MAX_STRING_BYTES, "string"),
        Node::List(items) => {
            validate_len(items.len(), MAX_LIST_LEN, "list")?;
            for item in items {
                validate_node_at(item, registry, depth + 1, count)?;
            }
            Ok(())
        }
        Node::Map(map) => {
            validate_len(map.len(), MAX_MAP_LEN, "map")?;
            for (key, value) in map {
                validate_key(key)?;
                validate_node_at(value, registry, depth + 1, count)?;
            }
            Ok(())
        }
        Node::Object(object) => {
            validate_type_name(&object.type_name)?;
            let schema = registry
                .object(&object.type_name)
                .ok_or(SyncStateError::UnknownObjectType)?;
            validate_object_fields(object, schema, registry, depth, count)
        }
        Node::Domain(domain) => {
            validate_type_name(&domain.type_name)?;
            let dtype = registry
                .domain(&domain.type_name, domain.version)
                .ok_or(SyncStateError::UnknownDomainType)?;
            if dtype.validate(&domain.payload) {
                Ok(())
            } else {
                Err(SyncStateError::InvalidDomainPayload)
            }
        }
    }
}

fn validate_object_fields(
    object: &crate::node::ObjectNode,
    schema: &dyn crate::schema::ObjectSchema,
    registry: &Registry,
    depth: usize,
    count: &mut usize,
) -> Result<(), SyncStateError> {
    for (field, value) in &object.fields {
        validate_key(field)?;
        let field_type = schema
            .field(field)
            .ok_or(SyncStateError::ObjectSchemaViolation)?;
        if value.kind() != field_type.kind() {
            return Err(SyncStateError::ObjectSchemaViolation);
        }
        validate_node_at(value, registry, depth + 1, count)?;
    }
    for (name, field_type) in schema.fields() {
        if matches!(field_type, FieldType::Required(_)) && !object.fields.contains_key(*name) {
            return Err(SyncStateError::ObjectSchemaViolation);
        }
    }
    Ok(())
}

/// Validates path bounds: depth, serialized byte size, key lengths (SP-53).
///
/// # Errors
///
/// [`SyncStateError::Bound`] on any violated path bound.
pub fn validate_path(path: &Path) -> Result<(), SyncStateError> {
    validate_len(path.segments().len(), MAX_PATH_DEPTH, "path_depth")?;
    for segment in path.segments() {
        if let Segment::Key(key) = segment {
            validate_key(key)?;
        }
    }
    let encoded = postcard::to_allocvec(path).map_err(|_| SyncStateError::Decode)?;
    validate_bytes(encoded.len(), MAX_PATH_BYTES, "path_bytes")
}

/// Validates a batch against the stream family's registry: non-empty
/// (SP-44), within `MAX_BATCH_OPS`, every path in bounds, and every
/// embedded node payload a valid complete subtree (SP-25).
///
/// # Errors
///
/// [`SyncStateError::EmptyBatch`], [`SyncStateError::Bound`], or a
/// payload validation variant.
pub fn validate_batch(batch: &Batch, registry: &Registry) -> Result<(), SyncStateError> {
    if batch.ops().is_empty() {
        return Err(SyncStateError::EmptyBatch);
    }
    validate_len(batch.ops().len(), MAX_BATCH_OPS, "batch_ops")?;
    for delta in batch.ops() {
        validate_path(&delta.path)?;
        validate_op_shape(&delta.op, registry)?;
    }
    Ok(())
}

/// Validates an op payload's own bounds, before any state-dependent check.
fn validate_op_shape(op: &Op, registry: &Registry) -> Result<(), SyncStateError> {
    match op {
        Op::Set(node) => validate_node(node, registry),
        Op::ListInsert { node, .. } | Op::ListSet { node, .. } | Op::MapSet { node, .. } => {
            validate_node(node, registry)
        }
        Op::ObjectSet { field, node } => {
            validate_key(field)?;
            validate_node(node, registry)
        }
        Op::InsertText { text, .. } => validate_bytes(text.len(), MAX_STRING_BYTES, "string"),
        Op::DeleteText { .. } | Op::ListRemove { .. } => Ok(()),
        Op::MapRemove { key } => validate_key(key),
        Op::ObjectClear { field } => validate_key(field),
        // A patch carries no type name, so no shape check exists at this
        // layer: the target node's owner type validates the patch through
        // `apply_patch` at apply time, and the output through `validate`
        // (SP-40, SP-92).
        Op::DomainPatch { .. } => Ok(()),
    }
}

fn validate_key(key: &str) -> Result<(), SyncStateError> {
    validate_bytes(key.len(), MAX_KEY_BYTES, "key")
}

fn validate_type_name(type_name: &str) -> Result<(), SyncStateError> {
    validate_bytes(type_name.len(), MAX_TYPE_NAME_BYTES, "type_name")
}

fn validate_len(len: usize, max: usize, what: &'static str) -> Result<(), SyncStateError> {
    if len > max {
        Err(SyncStateError::Bound { what })
    } else {
        Ok(())
    }
}

fn validate_bytes(len: usize, max: usize, what: &'static str) -> Result<(), SyncStateError> {
    validate_len(len, max, what)
}
