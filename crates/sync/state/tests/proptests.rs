//! Deterministic proptest coverage of the INV-SP-1..INV-SP-3 invariants of
//! `docs/specs/core/04-sync-state.md`.

use lattice_sync_state::{
    Batch, DeltaOp, DomainNode, DomainType, FieldType, Node, NodeKind, ObjectNode, ObjectSchema,
    Op, Path, Registry, Segment, apply_batch, decode_node, encode_node,
};
use proptest::prelude::*;

// Schema-valid object and domain nodes exercise the registry-checked
// branches of validation, apply, and canonical encoding. Both mocks are
// minimal fixed shapes, so generated nodes always validate against
// `test_registry` and the roundtrip invariant covers every node kind.

struct SessionSchema;

impl ObjectSchema for SessionSchema {
    fn type_name(&self) -> &'static str {
        "session"
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("title", FieldType::Required(NodeKind::String)),
            ("note", FieldType::Optional(NodeKind::String)),
        ]
    }
}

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

fn test_registry() -> Registry {
    Registry::new()
        .with_object(SessionSchema)
        .with_domain(CounterV1)
}

fn arb_object() -> impl Strategy<Value = Node> {
    ("[a-z]{0,8}", prop::option::of("[a-z]{0,8}")).prop_map(|(title, note)| {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("title".to_owned(), Node::String(title));
        if let Some(note) = note {
            fields.insert("note".to_owned(), Node::String(note));
        }
        Node::Object(ObjectNode {
            type_name: "session".to_owned(),
            fields,
        })
    })
}

fn arb_domain() -> impl Strategy<Value = Node> {
    prop::collection::vec(any::<u8>(), 8..=8).prop_map(|payload| {
        Node::Domain(DomainNode {
            type_name: "counter".to_owned(),
            version: 1,
            payload,
        })
    })
}

fn leaf() -> impl Strategy<Value = Node> {
    prop_oneof![
        Just(Node::Null),
        any::<bool>().prop_map(Node::Bool),
        // NaN excluded: it is never valid in a tree (SP-76).
        any::<f64>().prop_filter_map("no NaN leaves", |v| Node::number(v).ok()),
        "[a-z]{0,8}".prop_map(Node::String),
        arb_object(),
        arb_domain(),
    ]
}

fn arb_node() -> impl Strategy<Value = Node> {
    leaf().prop_recursive(3, 24, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Node::List),
            prop::collection::btree_map("[a-z]{1,4}", inner, 0..4).prop_map(Node::Map),
        ]
    })
}

fn arb_segment() -> impl Strategy<Value = Segment> {
    prop_oneof![
        "[a-z]{1,3}".prop_map(Segment::Key),
        (0..4_u32).prop_map(Segment::Index),
    ]
}

fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        leaf().prop_map(Op::Set),
        (0..4_u32, "[a-z]{0,3}").prop_map(|(at, text)| Op::InsertText { at, text }),
        (0..4_u32, 0..3_u32).prop_map(|(at, len)| Op::DeleteText { at, len }),
        (0..3_u32).prop_map(|idx| Op::ListInsert {
            idx,
            node: Node::Null
        }),
        (0..3_u32).prop_map(|idx| Op::ListRemove { idx }),
        (0..3_u32).prop_map(|idx| Op::ListSet {
            idx,
            node: Node::Null
        }),
        "[a-z]{1,3}".prop_map(|key| Op::MapSet {
            key,
            node: Node::Null
        }),
        "[a-z]{1,3}".prop_map(|key| Op::MapRemove { key }),
        "[a-z]{1,3}".prop_map(|field| Op::ObjectSet {
            field,
            node: Node::Null
        }),
        "[a-z]{1,3}".prop_map(|field| Op::ObjectClear { field }),
        prop::collection::vec(any::<u8>(), 0..8).prop_map(|payload| Op::DomainPatch { payload }),
    ]
}

fn arb_batch() -> impl Strategy<Value = Batch> {
    prop::collection::vec((prop::collection::vec(arb_segment(), 0..3), arb_op()), 1..5).prop_map(
        |ops| {
            Batch::new(
                ops.into_iter()
                    .map(|(segments, op)| DeltaOp::new(Path::new(segments), op))
                    .collect(),
            )
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// INV-SP-2: canonical encoding round-trips and equal states encode to
    /// equal bytes.
    #[test]
    fn canonical_encoding_roundtrip(node in arb_node()) {
        let bytes = encode_node(&node);
        let back = decode_node(&bytes, &test_registry()).expect("canonical bytes decode");
        prop_assert_eq!(&back, &node);
        prop_assert_eq!(encode_node(&back), bytes);
    }

    /// INV-SP-1: applying the same delta sequence yields identical states,
    /// and INV-SP-3: a corrupt batch never partially applies.
    #[test]
    fn apply_determinism_and_atomicity(state in arb_node(), batch in arb_batch()) {
        let mut first = state.clone();
        let mut second = state.clone();
        let result_first = apply_batch(&mut first, &batch, &test_registry());
        let result_second = apply_batch(&mut second, &batch, &test_registry());
        prop_assert_eq!(result_first.clone(), result_second);
        prop_assert_eq!(&first, &second);
        if result_first.is_err() {
            prop_assert_eq!(&first, &state, "corrupt batch left no partial application");
        }
    }

    /// Decoding arbitrary bytes never panics.
    #[test]
    fn decode_never_panics(bytes in prop::collection::vec(any::<u8>(), 0..64)) {
        // bytes are arbitrary; only the absence of a panic matters, so the
        // result is deliberately dropped.
        drop(decode_node(&bytes, &test_registry()));
    }
}
