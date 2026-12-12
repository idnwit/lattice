use std::collections::BTreeMap;

use crate::node::NodeKind;
use crate::op::{Batch, DeltaOp, Op};
use crate::path::{Path, Segment};
use crate::schema::{DomainType, FieldType, ObjectSchema, Registry, StreamValidator};
use crate::validate::validate_batch;
use crate::{
    MAX_BATCH_OPS, MAX_KEY_BYTES, MAX_LIST_LEN, MAX_MAP_LEN, MAX_NODE_DEPTH, MAX_NODES,
    MAX_PATH_BYTES, MAX_PATH_DEPTH, MAX_STRING_BYTES, MAX_TYPE_NAME_BYTES, Node, Number,
    SyncStateError, apply_batch, decode_batch, decode_node, encode_batch, encode_node,
};

fn map(pairs: &[(&str, Node)]) -> Node {
    Node::Map(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    )
}

fn apply(state: &mut Node, path: Path, op: Op) -> Result<(), SyncStateError> {
    apply_batch(
        state,
        &Batch::new(vec![DeltaOp::new(path, op)]),
        &Registry::new(),
    )
}

fn key_path(keys: &[&str]) -> Path {
    Path::new(keys.iter().map(|k| Segment::key(k)).collect())
}

// --- numbers: SP-76..SP-78 ---

#[test]
fn nan_is_rejected() {
    assert_eq!(Node::number(f64::NAN), Err(SyncStateError::Nan));
}

#[test]
fn negative_zero_canonicalizes_to_positive_zero() {
    let neg = Number::try_new(-0.0).expect("zero is valid");
    let pos = Number::try_new(0.0).expect("zero is valid");
    assert_eq!(neg, pos);
    assert_eq!(neg.get().to_bits(), 0.0_f64.to_bits());
}

#[test]
fn number_equality_is_bitwise() {
    let a = Number::try_new(1.5).expect("valid");
    let b = Number::try_new(1.5).expect("valid");
    let c = Number::try_new(2.5).expect("valid");
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn nan_payload_rejected_at_decode() {
    let mut bytes = vec![2_u8];
    bytes.extend_from_slice(&f64::NAN.to_le_bytes());
    assert_eq!(
        decode_node(&bytes, &Registry::new()),
        Err(SyncStateError::Decode)
    );
}

// --- string ops ---

#[test]
fn string_insert_and_delete_use_byte_offsets() {
    let mut state = Node::string("héllo");
    let at = "hé".len() as u32;
    apply(
        &mut state,
        Path::root(),
        Op::InsertText {
            at,
            text: "xy".into(),
        },
    )
    .expect("valid");
    assert_eq!(state, Node::string("héxyllo"));
    apply(&mut state, Path::root(), Op::DeleteText { at, len: 2 }).expect("valid");
    assert_eq!(state, Node::string("héllo"));
}

#[test]
fn string_op_off_char_boundary_is_corruption() {
    let mut state = Node::string("héllo");
    let result = apply(
        &mut state,
        Path::root(),
        Op::InsertText {
            at: 2,
            text: "x".into(),
        },
    );
    assert_eq!(
        result,
        Err(SyncStateError::BadStringOffset),
        "case=mid-char"
    );
    let result = apply(&mut state, Path::root(), Op::DeleteText { at: 0, len: 2 });
    assert_eq!(
        result,
        Err(SyncStateError::BadStringOffset),
        "case=end-mid-char"
    );
}

#[test]
fn string_op_out_of_range_is_corruption() {
    let mut state = Node::string("abc");
    let result = apply(
        &mut state,
        Path::root(),
        Op::InsertText {
            at: 4,
            text: "x".into(),
        },
    );
    assert_eq!(result, Err(SyncStateError::BadStringOffset));
    let result = apply(&mut state, Path::root(), Op::DeleteText { at: 1, len: 3 });
    assert_eq!(result, Err(SyncStateError::BadStringOffset));
}

// --- list ops ---

#[test]
fn list_ops_apply_in_batch_positions() {
    let mut state = Node::List(vec![Node::string("a"), Node::string("c")]);
    apply(
        &mut state,
        Path::root(),
        Op::ListInsert {
            idx: 1,
            node: Node::string("b"),
        },
    )
    .expect("ok");
    apply(
        &mut state,
        Path::root(),
        Op::ListSet {
            idx: 2,
            node: Node::Bool(true),
        },
    )
    .expect("ok");
    apply(&mut state, Path::root(), Op::ListRemove { idx: 0 }).expect("ok");
    assert_eq!(state, Node::List(vec![Node::string("b"), Node::Bool(true)]));
}

#[test]
fn list_out_of_range_is_corruption() {
    let mut state = Node::List(vec![]);
    assert_eq!(
        apply(&mut state, Path::root(), Op::ListRemove { idx: 0 }),
        Err(SyncStateError::ListOutOfRange),
        "case=remove-empty"
    );
    assert_eq!(
        apply(
            &mut state,
            Path::root(),
            Op::ListInsert {
                idx: 1,
                node: Node::Null
            }
        ),
        Err(SyncStateError::ListOutOfRange),
        "case=insert-past-end"
    );
    assert_eq!(
        apply(
            &mut state,
            Path::root(),
            Op::ListSet {
                idx: 0,
                node: Node::Null
            }
        ),
        Err(SyncStateError::ListOutOfRange),
        "case=set-empty"
    );
}

// --- map ops ---

#[test]
fn map_remove_of_absent_key_is_corruption() {
    let mut state = map(&[]);
    assert_eq!(
        apply(&mut state, Path::root(), Op::MapRemove { key: "k".into() }),
        Err(SyncStateError::AbsentKey)
    );
}

// --- paths and types: SP-21, SP-22, SP-39, SP-43 ---

#[test]
fn empty_path_targets_root() {
    let mut state = Node::Null;
    apply(&mut state, Path::root(), Op::Set(Node::string("root"))).expect("valid");
    assert_eq!(state, Node::string("root"));
}

#[test]
fn unresolved_mid_path_segment_is_corruption() {
    let mut state = map(&[("a", map(&[]))]);
    let path = key_path(&["a", "missing", "deeper"]);
    assert_eq!(
        apply(&mut state, path, Op::Set(Node::Null)),
        Err(SyncStateError::PathUnresolved)
    );
}

#[test]
fn wrong_segment_kind_is_type_mismatch() {
    let mut state = map(&[("a", Node::List(vec![Node::Null]))]);
    assert_eq!(
        apply(&mut state, key_path(&["a", "b"]), Op::Set(Node::Null)),
        Err(SyncStateError::TypeMismatch),
        "case=key-into-list"
    );
    let mut state = Node::Null;
    assert_eq!(
        apply(&mut state, key_path(&["x"]), Op::Set(Node::Null)),
        Err(SyncStateError::TypeMismatch),
        "case=descend-into-leaf"
    );
}

#[test]
fn wrong_op_for_target_is_type_mismatch() {
    let mut state = map(&[("s", Node::string("abc"))]);
    assert_eq!(
        apply(&mut state, key_path(&["s"]), Op::ListRemove { idx: 0 }),
        Err(SyncStateError::TypeMismatch)
    );
}

// --- batch semantics: SP-2, SP-26, SP-44 ---

#[test]
fn batch_ops_apply_in_order_against_evolved_state() {
    let mut state = map(&[]);
    let batch = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::map_set("l", Node::List(vec![]))),
        DeltaOp::new(
            key_path(&["l"]),
            Op::ListInsert {
                idx: 0,
                node: Node::string("x"),
            },
        ),
        DeltaOp::new(
            key_path(&["l"]),
            Op::ListInsert {
                idx: 0,
                node: Node::string("y"),
            },
        ),
    ]);
    apply_batch(&mut state, &batch, &Registry::new()).expect("valid");
    let want = map(&[("l", Node::List(vec![Node::string("y"), Node::string("x")]))]);
    assert_eq!(state, want);
}

#[test]
fn batch_atomicity() {
    let mut state = map(&[("a", Node::string("1"))]);
    let before = state.clone();
    let batch = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::map_set("b", Node::string("2"))),
        DeltaOp::new(
            Path::root(),
            Op::MapRemove {
                key: "absent".into(),
            },
        ),
    ]);
    let result = apply_batch(&mut state, &batch, &Registry::new());
    assert_eq!(result, Err(SyncStateError::AbsentKey));
    assert_eq!(state, before, "no partial application survives");
}

#[test]
fn empty_batch_is_invalid() {
    assert_eq!(
        validate_batch(&Batch::new(vec![]), &Registry::new()),
        Err(SyncStateError::EmptyBatch)
    );
}

#[test]
fn move_is_remove_plus_insert_in_one_batch() {
    let mut state = map(&[("a", Node::string("x")), ("l", Node::List(vec![]))]);
    let batch = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::MapRemove { key: "a".into() }),
        DeltaOp::new(
            key_path(&["l"]),
            Op::ListInsert {
                idx: 0,
                node: Node::string("x"),
            },
        ),
    ]);
    apply_batch(&mut state, &batch, &Registry::new()).expect("valid");
    assert_eq!(state, map(&[("l", Node::List(vec![Node::string("x")]))]));
}

// --- replacement rules: SP-45..SP-48 ---

#[test]
fn schema_free_positions_accept_any_type_replacement() {
    let mut state = map(&[("k", Node::string("text"))]);
    apply(&mut state, key_path(&["k"]), Op::Set(Node::List(vec![]))).expect("schema-free");
    assert_eq!(state, map(&[("k", Node::List(vec![]))]));
}

#[test]
fn set_replaces_subtree_wholesale() {
    let mut state = map(&[("k", map(&[("inner", Node::Bool(true))]))]);
    apply(&mut state, key_path(&["k"]), Op::Set(map(&[]))).expect("valid");
    assert_eq!(state, map(&[("k", map(&[]))]));
}

// --- object semantics ---

struct SessionSchema;

impl ObjectSchema for SessionSchema {
    fn type_name(&self) -> &'static str {
        "session"
    }

    // `field` is the provided default lookup over `fields`, so the mock
    // carries exactly one source of truth for the schema shape.
    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("title", FieldType::Required(NodeKind::String)),
            ("note", FieldType::Optional(NodeKind::String)),
        ]
    }
}

fn session_registry() -> Registry {
    Registry::new().with_object(SessionSchema)
}

fn session(fields: &[(&str, Node)]) -> Node {
    Node::Object(crate::ObjectNode {
        type_name: "session".into(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    })
}

fn apply_reg(
    state: &mut Node,
    path: Path,
    op: Op,
    registry: &Registry,
) -> Result<(), SyncStateError> {
    apply_batch(state, &Batch::new(vec![DeltaOp::new(path, op)]), registry)
}

#[test]
fn object_set_validates_field_type() {
    let registry = session_registry();
    let mut state = session(&[("title", Node::string("t"))]);
    let op = Op::ObjectSet {
        field: "title".into(),
        node: Node::Bool(true),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::TypeMismatch),
        "case=wrong-type"
    );
    let op = Op::ObjectSet {
        field: "unknown".into(),
        node: Node::string("x"),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::UnknownField),
        "case=unknown-field"
    );
}

#[test]
fn object_clear_rules() {
    let registry = session_registry();
    let mut state = session(&[("title", Node::string("t")), ("note", Node::string("n"))]);
    let op = Op::ObjectClear {
        field: "title".into(),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::RequiredField),
        "case=required-clear"
    );
    let op = Op::ObjectClear {
        field: "note".into(),
    };
    apply_reg(&mut state, Path::root(), op, &registry).expect("optional clear is valid");
    assert_eq!(state, session(&[("title", Node::string("t"))]));
    let op = Op::ObjectClear {
        field: "note".into(),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::RequiredField),
        "case=absent-clear"
    );
}

#[test]
fn object_field_position_enforces_schema_type_on_set() {
    let registry = session_registry();
    let mut state = session(&[("title", Node::string("t"))]);
    let op = Op::Set(Node::Bool(true));
    assert_eq!(
        apply_reg(&mut state, key_path(&["title"]), op, &registry),
        Err(SyncStateError::TypeMismatch)
    );
    let op = Op::Set(Node::string("new"));
    apply_reg(&mut state, key_path(&["title"]), op, &registry).expect("matching type is valid");
}

#[test]
fn unknown_object_type_is_corruption() {
    let mut state = session(&[("title", Node::string("t"))]);
    let op = Op::ObjectSet {
        field: "title".into(),
        node: Node::string("x"),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &Registry::new()),
        Err(SyncStateError::UnknownObjectType)
    );
}

#[test]
fn invalid_object_node_rejected_in_validation() {
    let missing_required = session(&[("note", Node::string("n"))]);
    assert_eq!(
        crate::validate_node(&missing_required, &session_registry()),
        Err(SyncStateError::ObjectSchemaViolation),
        "case=missing-required"
    );
    let extra = session(&[("title", Node::string("t")), ("zzz", Node::Null)]);
    assert_eq!(
        crate::validate_node(&extra, &session_registry()),
        Err(SyncStateError::ObjectSchemaViolation),
        "case=unknown-field-in-node"
    );
}

// --- domain semantics ---

struct CounterV1;

impl DomainType for CounterV1 {
    fn type_name(&self) -> &'static str {
        "counter"
    }

    fn version(&self) -> u32 {
        1
    }

    fn validate(&self, payload: &[u8]) -> bool {
        payload.len() == 8
    }

    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
        if patch.len() != 8 || !self.validate(state) {
            return None;
        }
        Some(patch.to_vec())
    }
}

fn counter(payload: &[u8], version: u32) -> Node {
    Node::Domain(crate::DomainNode {
        type_name: "counter".into(),
        version,
        payload: payload.to_vec(),
    })
}

fn counter_registry() -> Registry {
    Registry::new().with_domain(CounterV1)
}

#[test]
fn domain_patch_applies_through_owner_validation() {
    let registry = counter_registry();
    let mut state = counter(&[0; 8], 1);
    let op = Op::DomainPatch {
        payload: vec![7; 8],
    };
    apply_reg(&mut state, Path::root(), op, &registry).expect("valid patch");
    assert_eq!(state, counter(&[7; 8], 1));
    let op = Op::DomainPatch {
        payload: vec![1; 4],
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::InvalidDomainPayload),
        "case=bad-patch"
    );
}

#[test]
fn unknown_domain_type_or_version_is_corruption() {
    let registry = counter_registry();
    let mut state = counter(&[0; 8], 2);
    let op = Op::DomainPatch {
        payload: vec![7; 8],
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::UnknownDomainType),
        "case=bad-version"
    );
}

#[test]
fn domain_nodes_never_descend() {
    let registry = counter_registry();
    let mut state = counter(&[0; 8], 1);
    let path = Path::new(vec![Segment::Index(0)]);
    assert_eq!(
        apply_reg(&mut state, path, Op::Set(Node::Null), &registry),
        Err(SyncStateError::TypeMismatch)
    );
}

#[test]
fn domain_set_requires_valid_snapshot() {
    let registry = counter_registry();
    let mut state = Node::Null;
    let good = Op::Set(counter(&[1; 8], 1));
    apply_reg(&mut state, Path::root(), good, &registry).expect("valid snapshot");
    let bad = Op::Set(counter(&[1; 4], 1));
    assert_eq!(
        apply_reg(&mut state, Path::root(), bad, &registry),
        Err(SyncStateError::InvalidDomainPayload),
        "case=invalid-snapshot"
    );
}

// --- encoding: SP-50..SP-52, SP-79..SP-82 ---

#[test]
fn wire_variant_order_golden_bytes() {
    assert_eq!(encode_node(&Node::Null), vec![0]);
    assert_eq!(encode_node(&Node::Bool(true)), vec![1, 1]);
    let mut number = vec![2_u8];
    number.extend_from_slice(&0.0_f64.to_le_bytes());
    assert_eq!(encode_node(&Node::number(0.0).expect("valid")), number);
    assert_eq!(encode_node(&Node::string("a")), vec![3, 1, b'a']);
    assert_eq!(encode_node(&Node::List(vec![])), vec![4, 0]);
    assert_eq!(encode_node(&Node::Map(BTreeMap::new())), vec![5, 0]);
    let object = session(&[]);
    assert_eq!(
        encode_node(&object),
        vec![6, 7, b's', b'e', b's', b's', b'i', b'o', b'n', 0],
        "case=object-type-then-fields"
    );
    let domain = counter(&[], 1);
    assert_eq!(
        encode_node(&domain),
        vec![7, 7, b'c', b'o', b'u', b'n', b't', b'e', b'r', 1, 0],
        "case=domain-type-version-payload"
    );
}

#[test]
fn canonical_encoding_roundtrip() {
    let node = map(&[
        (
            "z",
            Node::List(vec![Node::Bool(false), Node::number(-1.5).expect("valid")]),
        ),
        ("a", Node::string("x")),
    ]);
    let bytes = encode_node(&node);
    let back = decode_node(&bytes, &Registry::new()).expect("roundtrip");
    assert_eq!(back, node);
    assert_eq!(
        encode_node(&back),
        bytes,
        "equal states encode to equal bytes"
    );
}

#[test]
fn object_and_domain_roundtrip_through_depth_guarded_decode() {
    let object = session(&[
        ("title", Node::string("hello")),
        ("note", Node::string("world")),
    ]);
    let bytes = encode_node(&object);
    let back = decode_node(&bytes, &session_registry()).expect("object roundtrip");
    assert_eq!(back, object);

    let domain = counter(&[1; 8], 1);
    let bytes = encode_node(&domain);
    let back = decode_node(&bytes, &counter_registry()).expect("domain roundtrip");
    assert_eq!(back, domain);

    // Objects nested inside maps and lists cross every budgeted seed.
    let tree = map(&[("o", Node::List(vec![object.clone()]))]);
    let bytes = encode_node(&tree);
    let back = decode_node(&bytes, &session_registry()).expect("nested object roundtrip");
    assert_eq!(back, tree);
}

#[test]
fn noncanonical_map_key_order_is_rejected() {
    // map of 2 entries, keys "b" then "a", both null values.
    let bytes = vec![5_u8, 2, 1, b'b', 0, 1, b'a', 0];
    assert_eq!(
        decode_node(&bytes, &Registry::new()),
        Err(SyncStateError::Decode),
        "case=unsorted-keys"
    );
}

#[test]
fn trailing_bytes_are_rejected() {
    let bytes = vec![0_u8, 0];
    assert_eq!(
        decode_node(&bytes, &Registry::new()),
        Err(SyncStateError::Decode)
    );
}

#[test]
fn batch_wire_shape_roundtrips() {
    let batch = Batch::new(vec![
        DeltaOp::new(key_path(&["a"]), Op::DeleteText { at: 1, len: 2 }),
        DeltaOp::new(
            Path::new(vec![Segment::Index(3)]),
            Op::MapRemove { key: "k".into() },
        ),
    ]);
    let bytes = encode_batch(&batch);
    assert_eq!(decode_batch(&bytes, &Registry::new()), Ok(batch));
}

// --- bounds: SP-53 ---

#[test]
fn oversized_values_are_corruption() {
    let long = "x".repeat(MAX_STRING_BYTES + 1);
    assert_eq!(
        crate::validate_node(&Node::String(long), &Registry::new()),
        Err(SyncStateError::Bound { what: "string" }),
        "case=string"
    );
    let key = "k".repeat(MAX_KEY_BYTES + 1);
    assert_eq!(
        crate::validate_node(&map(&[(&key, Node::Null)]), &Registry::new()),
        Err(SyncStateError::Bound { what: "key" }),
        "case=key"
    );
    assert_eq!(
        crate::validate_node(
            &Node::List(vec![Node::Null; MAX_LIST_LEN + 1]),
            &Registry::new()
        ),
        Err(SyncStateError::Bound { what: "list" }),
        "case=list"
    );
    let deep = Path::new(vec![Segment::Index(0); MAX_PATH_DEPTH + 1]);
    assert_eq!(
        crate::validate_path(&deep),
        Err(SyncStateError::Bound { what: "path_depth" }),
        "case=path-depth"
    );
}

#[test]
fn insert_growing_past_string_bound_is_corruption() {
    let mut state = Node::string(&"x".repeat(MAX_STRING_BYTES));
    let result = apply(
        &mut state,
        Path::root(),
        Op::InsertText {
            at: 0,
            text: "y".into(),
        },
    );
    assert_eq!(result, Err(SyncStateError::Bound { what: "string" }));
}

#[test]
fn error_codes_are_stable() {
    assert_eq!(SyncStateError::Decode.code(), "sync_state.decode");
    assert_eq!(SyncStateError::Nan.code(), "sync_state.nan");
    assert_eq!(SyncStateError::EmptyBatch.code(), "sync_state.empty_batch");
}

// --- tree depth and count bounds: SP-91 ---

/// Builds `depth` single-element lists nesting a null leaf: tree depth
/// `depth + 1`, iterative so construction never recurses.
fn nested_list(depth: usize) -> Node {
    let mut node = Node::Null;
    for _ in 0..depth {
        node = Node::List(vec![node]);
    }
    node
}

/// Wire bytes of `depth` nested single-element lists around a null leaf:
/// variant 4 then len 1 per level, variant 0 at the bottom.
fn nested_list_bytes(depth: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(depth * 2 + 1);
    for _ in 0..depth {
        bytes.extend_from_slice(&[4, 1]);
    }
    bytes.push(0);
    bytes
}

#[test]
fn validate_enforces_depth_bound() {
    let at_bound = nested_list(MAX_NODE_DEPTH - 1);
    crate::validate_node(&at_bound, &Registry::new()).expect("depth MAX_NODE_DEPTH is valid");
    let past_bound = nested_list(MAX_NODE_DEPTH);
    assert_eq!(
        crate::validate_node(&past_bound, &Registry::new()),
        Err(SyncStateError::Bound { what: "node_depth" })
    );
}

#[test]
fn decode_enforces_depth_bound_without_recursing_past_it() {
    let at_bound = nested_list_bytes(MAX_NODE_DEPTH - 1);
    decode_node(&at_bound, &Registry::new()).expect("depth MAX_NODE_DEPTH decodes");
    let past_bound = nested_list_bytes(MAX_NODE_DEPTH);
    assert_eq!(
        decode_node(&past_bound, &Registry::new()),
        Err(SyncStateError::Decode)
    );
}

#[test]
fn adversarial_deep_nesting_errors_instead_of_crashing() {
    // 10k nested single-element lists: far past every bound. The depth
    // guard must cut off decode long before recursion nears the stack.
    let bytes = nested_list_bytes(10_000);
    assert_eq!(
        decode_node(&bytes, &Registry::new()),
        Err(SyncStateError::Decode)
    );
}

/// Root list of `inner` lists of three nulls each: `1 + 4 * inner` nodes.
fn wide_tree(inner: usize) -> Node {
    Node::List(vec![Node::List(vec![Node::Null; 3]); inner])
}

#[test]
fn validate_enforces_node_count_bound() {
    // Largest fixture within the bound: count `1 + 4 * inner <= MAX_NODES`.
    let inner_within = (MAX_NODES - 1) / 4;
    assert!(
        inner_within <= MAX_LIST_LEN,
        "fixture shape fits list bound"
    );
    let within = wide_tree(inner_within);
    crate::validate_node(&within, &Registry::new()).expect("within count bound");
    // One more inner list crosses the count bound while every list length
    // stays inside `MAX_LIST_LEN`.
    let inner_beyond = inner_within + 1;
    assert!(
        inner_beyond <= MAX_LIST_LEN,
        "fixture shape fits list bound"
    );
    assert!(1 + 4 * inner_beyond > MAX_NODES, "fixture crosses bound");
    let beyond = wide_tree(inner_beyond);
    assert_eq!(
        crate::validate_node(&beyond, &Registry::new()),
        Err(SyncStateError::Bound { what: "node_count" })
    );
}

#[test]
fn decode_enforces_node_count_bound() {
    let inner_beyond = (MAX_NODES - 1) / 4 + 1;
    let bytes = encode_node(&wide_tree(inner_beyond));
    assert_eq!(
        decode_node(&bytes, &Registry::new()),
        Err(SyncStateError::Bound { what: "node_count" })
    );
}

// --- batch decode validates embedded payloads: SP-25 ---

#[test]
fn decode_batch_rejects_invalid_embedded_payloads() {
    let oversized = Op::Set(Node::string(&"x".repeat(MAX_STRING_BYTES + 1)));
    let batch = Batch::new(vec![DeltaOp::new(Path::root(), oversized)]);
    let bytes = encode_batch(&batch);
    assert_eq!(
        decode_batch(&bytes, &Registry::new()),
        Err(SyncStateError::Bound { what: "string" }),
        "case=oversized-payload"
    );

    let deep = Op::Set(nested_list(MAX_NODE_DEPTH));
    let batch = Batch::new(vec![DeltaOp::new(Path::root(), deep)]);
    let bytes = encode_batch(&batch);
    assert_eq!(
        decode_batch(&bytes, &Registry::new()),
        Err(SyncStateError::Decode),
        "case=deep-payload: the depth guard rejects inside serde, before validation"
    );

    let unknown_object = Op::Set(Node::Object(crate::node::ObjectNode {
        type_name: "nosuch".into(),
        fields: BTreeMap::new(),
    }));
    let batch = Batch::new(vec![DeltaOp::new(Path::root(), unknown_object)]);
    let bytes = encode_batch(&batch);
    assert_eq!(
        decode_batch(&bytes, &Registry::new()),
        Err(SyncStateError::UnknownObjectType),
        "case=unknown-object-in-payload"
    );
}

// --- golden byte order: SP-79..SP-81 ---

fn wire<T: serde::Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).expect("in-memory encoding is infallible")
}

#[test]
fn segment_golden_bytes() {
    assert_eq!(
        wire(&Segment::key("ab")),
        vec![0, 2, b'a', b'b'],
        "case=key"
    );
    // u32 index varint: 300 = 0b1_0101100 encodes low-group first.
    assert_eq!(
        wire(&Segment::Index(300)),
        vec![1, 0xAC, 0x02],
        "case=index"
    );
}

#[test]
fn op_golden_bytes() {
    let cases: Vec<(Op, Vec<u8>)> = vec![
        (Op::Set(Node::Null), vec![0, 0]),
        (
            Op::InsertText {
                at: 5,
                text: "hi".into(),
            },
            vec![1, 5, 2, b'h', b'i'],
        ),
        (Op::DeleteText { at: 1, len: 2 }, vec![2, 1, 2]),
        (
            Op::ListInsert {
                idx: 3,
                node: Node::Null,
            },
            vec![3, 3, 0],
        ),
        (Op::ListRemove { idx: 7 }, vec![4, 7]),
        (
            Op::ListSet {
                idx: 2,
                node: Node::Null,
            },
            vec![5, 2, 0],
        ),
        (
            Op::MapSet {
                key: "k".into(),
                node: Node::Null,
            },
            vec![6, 1, b'k', 0],
        ),
        (Op::MapRemove { key: "k".into() }, vec![7, 1, b'k']),
        (
            Op::ObjectSet {
                field: "f".into(),
                node: Node::Null,
            },
            vec![8, 1, b'f', 0],
        ),
        (Op::ObjectClear { field: "f".into() }, vec![9, 1, b'f']),
        (
            Op::DomainPatch {
                payload: vec![1, 2],
            },
            vec![10, 2, 1, 2],
        ),
    ];
    for (op, expected) in cases {
        assert_eq!(wire(&op), expected, "op={op:?}");
    }
}

#[test]
fn delta_op_and_batch_golden_bytes() {
    // A delta op is the tuple `(path, op)` (SP-82): path segments in
    // order, then the op, no padding or separators.
    let delta = DeltaOp::new(Path::root(), Op::map_set("k", Node::Null));
    assert_eq!(
        wire(&delta),
        vec![0, 6, 1, b'k', 0],
        "case=delta-op-root-path"
    );
    let delta = DeltaOp::new(
        Path::new(vec![Segment::Index(2)]),
        Op::ListRemove { idx: 1 },
    );
    assert_eq!(
        wire(&delta),
        vec![1, 1, 2, 4, 1],
        "case=delta-op-index-path"
    );
    // A batch is a sequence of delta ops (SP-82): varint length, then
    // each op concatenated.
    let batch = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::map_set("k", Node::Null)),
        DeltaOp::new(
            Path::new(vec![Segment::Index(2)]),
            Op::ListRemove { idx: 1 },
        ),
    ]);
    assert_eq!(
        encode_batch(&batch),
        vec![2, 0, 6, 1, b'k', 0, 1, 1, 2, 4, 1],
        "case=batch-of-two"
    );
}

// --- public contract accessors ---

#[test]
fn contract_accessors_expose_batch_path_and_node_shape() {
    let batch = Batch::new(vec![DeltaOp::new(
        key_path(&["a"]),
        Op::map_set("b", Node::Bool(true)),
    )]);
    assert_eq!(batch.ops().len(), 1);
    assert_eq!(batch.ops()[0].path.segments(), &[Segment::key("a")]);
    let Op::MapSet { node, .. } = &batch.ops()[0].op else {
        panic!("op shape");
    };
    assert_eq!(node.kind(), crate::NodeKind::Bool);
}

// --- remaining bound constants stay pinned to decode behavior ---

#[test]
fn bound_constants_cover_batch_map_and_path() {
    let ops = vec![DeltaOp::new(Path::root(), Op::map_set("k", Node::Null)); MAX_BATCH_OPS + 1];
    assert_eq!(
        validate_batch(&Batch::new(ops), &Registry::new()),
        Err(SyncStateError::Bound { what: "batch_ops" })
    );

    let full_map = Node::Map(
        (0..MAX_MAP_LEN + 1)
            .map(|i| (format!("k{i}"), Node::Null))
            .collect(),
    );
    assert_eq!(
        crate::validate_node(&full_map, &Registry::new()),
        Err(SyncStateError::Bound { what: "map" })
    );

    // Each longest-key segment contributes at least `MAX_KEY_BYTES + 2`
    // encoded bytes (variant, length varint, key); enough of them overflow
    // the serialized path bound while passing the depth and key checks.
    let segments = MAX_PATH_BYTES / (MAX_KEY_BYTES + 2) + 1;
    assert!(segments <= MAX_PATH_DEPTH, "fixture passes the depth check");
    let long_key_path = Path::new(vec![Segment::key(&"k".repeat(MAX_KEY_BYTES)); segments]);
    assert_eq!(
        crate::validate_path(&long_key_path),
        Err(SyncStateError::Bound { what: "path_bytes" }),
        "longest keys plus overhead overflow the serialized path bound"
    );
}

// --- type name bound: SP-94 ---

#[test]
fn type_names_carry_their_own_bound() {
    // Distinct from `MAX_KEY_BYTES`: a type name longer than
    // `MAX_TYPE_NAME_BYTES` but shorter than `MAX_KEY_BYTES` still fails.
    const _: () = assert!(MAX_TYPE_NAME_BYTES < MAX_KEY_BYTES, "bounds are distinct");
    let long_name = "t".repeat(MAX_TYPE_NAME_BYTES + 1);
    assert!(long_name.len() <= MAX_KEY_BYTES, "fixture passes key bound");
    let object = Node::Object(crate::ObjectNode {
        type_name: long_name.clone(),
        fields: BTreeMap::new(),
    });
    assert_eq!(
        crate::validate_node(&object, &Registry::new()),
        Err(SyncStateError::Bound { what: "type_name" }),
        "case=object-type-name"
    );
    let domain = Node::Domain(crate::DomainNode {
        type_name: long_name,
        version: 1,
        payload: vec![0; 8],
    });
    assert_eq!(
        crate::validate_node(&domain, &counter_registry()),
        Err(SyncStateError::Bound { what: "type_name" }),
        "case=domain-type-name"
    );
}

// --- post-apply tree validation: SP-93 ---

#[test]
fn batch_committing_invalid_resulting_tree_never_commits() {
    // Pre-existing invalid state: construction is unchecked, so an owner
    // bug can place an oversized string in memory. Every op of the batch
    // is valid in itself, yet the resulting tree still carries the invalid
    // node, so nothing may commit.
    let oversized = Node::string(&"x".repeat(MAX_STRING_BYTES + 1));
    let mut state = map(&[("a", Node::Null), ("bad", oversized)]);
    let before = state.clone();
    let batch = Batch::new(vec![DeltaOp::new(
        key_path(&["a"]),
        Op::Set(Node::Bool(true)),
    )]);
    let result = apply_batch(&mut state, &batch, &Registry::new());
    assert_eq!(
        result,
        Err(SyncStateError::Bound { what: "string" }),
        "case=invalid-pre-existing-state"
    );
    assert_eq!(state, before, "no partial application survives");
}

#[test]
fn batch_growing_past_aggregate_node_count_never_commits() {
    // Each inserted subtree is a valid payload within `MAX_NODES` on its
    // own; only the aggregate of the pre-existing tree plus the insert
    // crosses the bound, which no per-op check can see.
    let inner = MAX_NODES / 8;
    let subtree = wide_tree(inner);
    assert_eq!(
        crate::validate_node(&subtree, &Registry::new()),
        Ok(()),
        "each payload is valid on its own"
    );
    let mut state = Node::List(vec![subtree.clone()]);
    crate::validate_node(&state, &Registry::new()).expect("initial state is valid");
    let before = state.clone();
    let batch = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::ListInsert {
            idx: 1,
            node: subtree,
        },
    )]);
    let result = apply_batch(&mut state, &batch, &Registry::new());
    assert_eq!(
        result,
        Err(SyncStateError::Bound { what: "node_count" }),
        "case=aggregate-node-count-growth"
    );
    assert_eq!(state, before, "no partial application survives");
}

// --- absent-only optional fields: SP-48 ---

#[test]
fn optional_string_field_rejects_explicit_null() {
    let registry = session_registry();
    let mut state = session(&[("title", Node::string("t")), ("note", Node::string("n"))]);
    let before = state.clone();
    let op = Op::ObjectSet {
        field: "note".into(),
        node: Node::Null,
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::TypeMismatch),
        "case=object-set-null"
    );
    assert_eq!(
        apply_reg(
            &mut state,
            key_path(&["note"]),
            Op::Set(Node::Null),
            &registry
        ),
        Err(SyncStateError::TypeMismatch),
        "case=path-set-null"
    );
    assert_eq!(state, before, "no partial application survives");
    // Absence stays valid, and `clear` remains the only removal.
    let op = Op::ObjectClear {
        field: "note".into(),
    };
    apply_reg(&mut state, Path::root(), op, &registry).expect("clear is valid");
    crate::validate_tree(&state, &registry).expect("absent optional field is valid");
}

struct NullBagSchema;

impl ObjectSchema for NullBagSchema {
    fn type_name(&self) -> &'static str {
        "nullbag"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("id", FieldType::Required(NodeKind::String)),
            ("maybe", FieldType::Optional(NodeKind::Null)),
        ]
    }
}

fn nullbag(fields: &[(&str, Node)]) -> Node {
    Node::Object(crate::ObjectNode {
        type_name: "nullbag".into(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    })
}

#[test]
fn null_kind_field_accepts_explicit_null_as_present_value() {
    let registry = Registry::new().with_object(NullBagSchema);
    let present_null = nullbag(&[("id", Node::string("x")), ("maybe", Node::Null)]);
    crate::validate_tree(&present_null, &registry)
        .expect("present null matches declared Null kind");
    let mut state = nullbag(&[("id", Node::string("x"))]);
    let op = Op::ObjectSet {
        field: "maybe".into(),
        node: Node::Null,
    };
    apply_reg(&mut state, Path::root(), op, &registry).expect("set null on Null field is valid");
    let op = Op::ObjectSet {
        field: "maybe".into(),
        node: Node::string("no"),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::TypeMismatch),
        "case=non-null-on-null-field"
    );
}

// --- domain replacement follows ordinary position rules: SP-49 ---

struct CounterV2;

impl DomainType for CounterV2 {
    fn type_name(&self) -> &'static str {
        "counter"
    }

    fn version(&self) -> u32 {
        2
    }

    fn validate(&self, payload: &[u8]) -> bool {
        payload.len() == 4
    }

    fn apply_patch(&self, state: &[u8], patch: &[u8]) -> Option<Vec<u8>> {
        if patch.len() != 4 || !self.validate(state) {
            return None;
        }
        Some(patch.to_vec())
    }
}

fn counter_v12_registry() -> Registry {
    Registry::new()
        .with_domain(CounterV1)
        .with_domain(CounterV2)
}

#[test]
fn schema_free_domain_replacement_accepts_any_valid_kind() {
    let registry = counter_v12_registry();
    let mut state = counter(&[0; 8], 1);
    apply_reg(&mut state, Path::root(), Op::Set(Node::Null), &registry)
        .expect("null may replace a domain node at the root");
    let mut state = counter(&[0; 8], 1);
    apply_reg(
        &mut state,
        Path::root(),
        Op::Set(Node::string("plain")),
        &registry,
    )
    .expect("a primitive may replace a domain node at the root");
    let mut state = counter(&[0; 8], 1);
    apply_reg(
        &mut state,
        Path::root(),
        Op::Set(counter(&[0; 4], 2)),
        &registry,
    )
    .expect("another registered domain version may replace");
    assert_eq!(state, counter(&[0; 4], 2));
    // Map values are schema-free positions too.
    let mut state = map(&[("k", counter(&[0; 8], 1))]);
    apply_reg(
        &mut state,
        key_path(&["k"]),
        Op::Set(Node::Bool(true)),
        &registry,
    )
    .expect("a primitive may replace a domain node in a map value");
}

struct DocSchema;

impl ObjectSchema for DocSchema {
    fn type_name(&self) -> &'static str {
        "doc"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[("data", FieldType::Required(NodeKind::Domain))]
    }
}

fn doc(data: Node) -> Node {
    Node::Object(crate::ObjectNode {
        type_name: "doc".into(),
        fields: [("data".to_owned(), data)].into_iter().collect(),
    })
}

#[test]
fn object_domain_field_is_not_pinned_to_one_type_version() {
    let registry = counter_v12_registry().with_object(DocSchema);
    let mut state = doc(counter(&[0; 8], 1));
    crate::validate_tree(&state, &registry).expect("counter v1 satisfies the Domain kind");
    let op = Op::ObjectSet {
        field: "data".into(),
        node: counter(&[0; 4], 2),
    };
    apply_reg(&mut state, Path::root(), op, &registry)
        .expect("counter v2 satisfies the same Domain kind");
    assert_eq!(state, doc(counter(&[0; 4], 2)));
    let op = Op::ObjectSet {
        field: "data".into(),
        node: Node::Domain(crate::DomainNode {
            type_name: "nosuch".into(),
            version: 1,
            payload: vec![0; 8],
        }),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::UnknownDomainType),
        "case=unregistered-domain-type"
    );
    let op = Op::ObjectSet {
        field: "data".into(),
        node: counter(&[0; 3], 1),
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::InvalidDomainPayload),
        "case=invalid-domain-payload"
    );
    let op = Op::ObjectSet {
        field: "data".into(),
        node: Node::Null,
    };
    assert_eq!(
        apply_reg(&mut state, Path::root(), op, &registry),
        Err(SyncStateError::TypeMismatch),
        "case=non-domain-kind"
    );
}

// --- whole-tree validation: SP-116, SP-117 ---

struct RequireKeyA;

impl StreamValidator for RequireKeyA {
    fn validate(&self, root: &Node) -> bool {
        matches!(root, Node::Map(map) if map.contains_key("a"))
    }
}

fn key_a_registry() -> Registry {
    Registry::new().with_stream_validator(RequireKeyA)
}

#[test]
fn stream_schema_error_code_is_stable() {
    assert_eq!(
        SyncStateError::StreamSchemaViolation.code(),
        "sync_state.stream_schema"
    );
}

#[test]
fn whole_tree_validator_rejects_invalid_snapshots() {
    let registry = key_a_registry();
    let invalid = map(&[("b", Node::Null)]);
    crate::validate_node(&invalid, &registry).expect("structural validation passes");
    assert_eq!(
        crate::validate_tree(&invalid, &registry),
        Err(SyncStateError::StreamSchemaViolation),
        "case=validate_tree"
    );
    let bytes = encode_node(&invalid);
    assert_eq!(
        decode_node(&bytes, &registry),
        Err(SyncStateError::StreamSchemaViolation),
        "case=decode_node"
    );
    let valid = map(&[("a", Node::Null)]);
    decode_node(&encode_node(&valid), &registry).expect("tree satisfying the validator decodes");
}

#[test]
fn whole_tree_validator_rejects_post_batch_tree_without_committing() {
    let registry = key_a_registry();
    let mut state = map(&[("a", Node::Null), ("b", Node::Null)]);
    let before = state.clone();
    let batch = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::MapRemove { key: "a".into() },
    )]);
    assert_eq!(
        apply_batch(&mut state, &batch, &registry),
        Err(SyncStateError::StreamSchemaViolation)
    );
    assert_eq!(state, before, "no partial application survives");
}

#[test]
fn batch_with_invalid_intermediate_but_valid_final_tree_commits() {
    let registry = key_a_registry();
    let mut state = map(&[("a", Node::string("old"))]);
    // After the remove the tree violates the validator; the final tree
    // satisfies it again, and only the final tree is validated.
    let batch = Batch::new(vec![
        DeltaOp::new(Path::root(), Op::MapRemove { key: "a".into() }),
        DeltaOp::new(Path::root(), Op::map_set("a", Node::Null)),
    ]);
    apply_batch(&mut state, &batch, &registry).expect("final-only whole-tree semantics");
    assert_eq!(state, map(&[("a", Node::Null)]));
}

#[test]
fn whole_tree_validator_never_applies_to_op_payload_subtrees() {
    let registry = key_a_registry();
    let mut state = map(&[("a", Node::Null)]);
    // The payload subtree is a map without key `a`: as a whole tree it
    // would fail the validator, but payloads validate structurally only.
    let batch = Batch::new(vec![DeltaOp::new(
        Path::root(),
        Op::map_set("b", map(&[("x", Node::Null)])),
    )]);
    apply_batch(&mut state, &batch, &registry).expect("payloads skip the whole-tree hook");
    assert_eq!(
        state,
        map(&[("a", Node::Null), ("b", map(&[("x", Node::Null)]))])
    );
    // Same at batch decode: the embedded payload never triggers the hook.
    let bytes = encode_batch(&batch);
    decode_batch(&bytes, &registry).expect("batch decode validates payloads structurally");
}
