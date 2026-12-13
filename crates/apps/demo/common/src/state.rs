use std::collections::BTreeMap;

use lattice_sync_state::{
    FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry, StreamValidator, decode_node,
    encode_node,
};

use crate::error::DemoError;

/// The exact object type name of demo instance state.
pub const DEMO_TYPE_NAME: &str = "demo_state";

/// Largest accepted UTF-8 note length in bytes.
///
/// `docs/specs/apps/00-demo.md` leaves the concrete value to this code
/// constant. 1024 bytes is small enough for one input event and one intent
/// while leaving ample headroom in their 8192-byte and 65536-byte contract
/// bounds.
pub const DEMO_MAX_NOTE_BYTES: usize = 1024;

/// Demo instance state in validated form.
#[derive(Clone, Debug, PartialEq)]
pub struct DemoState {
    count: f64,
    note: String,
}

impl DemoState {
    /// The DEMO-1 initial state: count zero and an empty note.
    pub const fn initial() -> Self {
        Self {
            count: 0.0,
            note: String::new(),
        }
    }

    /// The finite integer-valued counter.
    pub const fn count(&self) -> f64 {
        self.count
    }

    /// The last submitted note.
    pub fn note(&self) -> &str {
        &self.note
    }

    pub(crate) fn increment(&mut self) {
        self.count += 1.0;
    }

    pub(crate) fn decrement(&mut self) {
        self.count -= 1.0;
    }

    pub(crate) fn reset(&mut self) {
        self.count = 0.0;
    }

    pub(crate) fn set_note(&mut self, note: String) {
        self.note = note;
    }

    /// The complete root state node of this state.
    pub fn to_node(&self) -> Node {
        let mut fields = BTreeMap::new();
        fields.insert("count".to_owned(), number_node(self.count));
        fields.insert("note".to_owned(), Node::string(&self.note));
        Node::Object(ObjectNode {
            type_name: DEMO_TYPE_NAME.to_owned(),
            fields,
        })
    }

    fn is_valid(&self) -> bool {
        is_valid_count(self.count) && self.note.len() <= DEMO_MAX_NOTE_BYTES
    }
}

/// The registry for schema version 1 of the demo instance-state family.
pub fn demo_registry() -> Registry {
    Registry::new()
        .with_object(DemoObjectSchema)
        .with_stream_validator(DemoStreamValidator)
}

/// Canonical postcard `Node` encoding of one validated demo state.
pub fn encode_demo_state(state: &DemoState) -> Vec<u8> {
    encode_node(&state.to_node())
}

/// Decodes canonical complete committed state bytes and validates the exact
/// `demo_state` schema, including integer count and note-size invariants.
///
/// # Errors
///
/// [`DemoError::InvalidState`] for malformed, non-canonical, or
/// out-of-schema bytes.
pub fn decode_demo_state(bytes: &[u8]) -> Result<DemoState, DemoError> {
    let node = decode_node(bytes, &demo_registry()).map_err(|_| DemoError::InvalidState)?;
    state_from_node(&node).ok_or(DemoError::InvalidState)
}

pub(crate) fn validate_demo_state(state: &DemoState) -> Result<(), DemoError> {
    if state.is_valid() {
        Ok(())
    } else {
        Err(DemoError::InvalidState)
    }
}

#[expect(
    clippy::expect_used,
    reason = "DemoState construction and mutation validate count as finite, and Node::number rejects only NaN"
)]
fn number_node(count: f64) -> Node {
    Node::number(count).expect("validated demo count is never NaN")
}

fn state_from_node(node: &Node) -> Option<DemoState> {
    let Node::Object(object) = node else {
        return None;
    };
    if object.type_name != DEMO_TYPE_NAME || object.fields.len() != 2 {
        return None;
    }
    let count = match object.fields.get("count") {
        Some(Node::Number(number)) => number.get(),
        _ => return None,
    };
    let note = match object.fields.get("note") {
        Some(Node::String(note)) => note.clone(),
        _ => return None,
    };
    let state = DemoState { count, note };
    state.is_valid().then_some(state)
}

fn is_valid_count(count: f64) -> bool {
    count.is_finite() && count.fract() == 0.0
}

struct DemoObjectSchema;

impl ObjectSchema for DemoObjectSchema {
    fn type_name(&self) -> &'static str {
        DEMO_TYPE_NAME
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("count", FieldType::Required(NodeKind::Number)),
            ("note", FieldType::Required(NodeKind::String)),
        ]
    }
}

struct DemoStreamValidator;

impl StreamValidator for DemoStreamValidator {
    fn validate(&self, root: &Node) -> bool {
        state_from_node(root).is_some()
    }
}
