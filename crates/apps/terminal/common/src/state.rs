use std::collections::BTreeMap;

use lattice_sync_state::{
    DomainNode, FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry, StreamValidator,
    decode_node, encode_node,
};
use lattice_terminal_grid::{Snapshot, decode_snapshot, encode_snapshot, grid_screen_domain};

use crate::error::TermError;

/// Terminal instance-state object type name.
pub const TERMINAL_TYPE_NAME: &str = "terminal_state";
/// Scrollback metadata object type name.
pub const SCROLLBACK_META_TYPE_NAME: &str = "terminal_scrollback_meta";
/// GridScreen domain type name.
pub const GRID_SCREEN_TYPE_NAME: &str = "dev.lattice.terminal.grid_screen";
/// GridScreen domain version.
pub const GRID_SCREEN_VERSION: u32 = 1;
/// Largest synchronized title length in UTF-8 bytes.
pub const MAX_TITLE_BYTES: usize = 1024;
/// Largest exact integer in synced metadata (`2^53 - 1`).
pub const MAX_META_INTEGER: u64 = 9_007_199_254_740_991;

/// Mouse mode tokens in the synchronized state vocabulary.
pub const MOUSE_MODES: [&str; 5] = [
    "none",
    "press",
    "press_release",
    "button_motion",
    "any_motion",
];

/// Validated terminal app state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalState {
    snapshot: Snapshot,
    title: String,
    mouse_mode: String,
    epoch: u64,
    oldest_seq: u64,
    next_seq: u64,
}

impl TerminalState {
    /// Builds a validated state from its fields.
    ///
    /// # Errors
    ///
    /// [`TermError::InvalidState`] for a bound or range violation.
    pub fn try_new(
        snapshot: Snapshot,
        title: String,
        mouse_mode: String,
        epoch: u64,
        oldest_seq: u64,
        next_seq: u64,
    ) -> Result<Self, TermError> {
        let state = Self {
            snapshot,
            title,
            mouse_mode,
            epoch,
            oldest_seq,
            next_seq,
        };
        if state.is_valid() {
            Ok(state)
        } else {
            Err(TermError::InvalidState)
        }
    }

    fn is_valid(&self) -> bool {
        title_is_valid(&self.title) && mouse_mode_is_valid(&self.mouse_mode) && self.meta_valid()
    }

    fn meta_valid(&self) -> bool {
        self.epoch <= MAX_META_INTEGER
            && self.oldest_seq <= MAX_META_INTEGER
            && self.next_seq <= MAX_META_INTEGER
            && self.oldest_seq <= self.next_seq
    }

    /// Visible grid snapshot.
    pub const fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Sanitized truncated title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Mouse mode token.
    pub fn mouse_mode(&self) -> &str {
        &self.mouse_mode
    }

    /// Scrollback epoch.
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Lowest retained scrollback sequence.
    pub const fn oldest_seq(&self) -> u64 {
        self.oldest_seq
    }

    /// Next scrollback sequence.
    pub const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Complete root state node of this state.
    pub fn to_node(&self) -> Node {
        let screen = Node::Domain(DomainNode {
            type_name: GRID_SCREEN_TYPE_NAME.to_owned(),
            version: GRID_SCREEN_VERSION,
            payload: encode_snapshot(&self.snapshot),
        });
        let mut meta = BTreeMap::new();
        meta.insert("epoch".to_owned(), number_node(self.epoch));
        meta.insert("oldest_seq".to_owned(), number_node(self.oldest_seq));
        meta.insert("next_seq".to_owned(), number_node(self.next_seq));
        let mut fields = BTreeMap::new();
        fields.insert("mouse_mode".to_owned(), Node::string(&self.mouse_mode));
        fields.insert(
            "scrollback_meta".to_owned(),
            Node::Object(ObjectNode {
                type_name: SCROLLBACK_META_TYPE_NAME.to_owned(),
                fields: meta,
            }),
        );
        fields.insert("screen".to_owned(), screen);
        fields.insert("title".to_owned(), Node::string(&self.title));
        Node::Object(ObjectNode {
            type_name: TERMINAL_TYPE_NAME.to_owned(),
            fields,
        })
    }
}

/// Registry for schema version 1 of the terminal instance state.
pub fn terminal_registry() -> Registry {
    Registry::new()
        .with_domain(grid_screen_domain())
        .with_object(TerminalObjectSchema)
        .with_object(ScrollbackMetaSchema)
        .with_stream_validator(TerminalStreamValidator)
}

/// Canonical postcard `Node` encoding of one validated terminal state.
pub fn encode_terminal_state(state: &TerminalState) -> Vec<u8> {
    encode_node(&state.to_node())
}

/// Decodes canonical committed state bytes and validates the terminal schema.
///
/// # Errors
///
/// [`TermError::InvalidState`] for malformed, non-canonical, or invalid bytes.
pub fn decode_terminal_state(bytes: &[u8]) -> Result<TerminalState, TermError> {
    let node = decode_node(bytes, &terminal_registry()).map_err(|_| TermError::InvalidState)?;
    state_from_node(&node).ok_or(TermError::InvalidState)
}

pub(crate) fn state_from_node(node: &Node) -> Option<TerminalState> {
    let Node::Object(object) = node else {
        return None;
    };
    if object.type_name != TERMINAL_TYPE_NAME || object.fields.len() != 4 {
        return None;
    }
    let snapshot = match object.fields.get("screen") {
        Some(Node::Domain(domain))
            if domain.type_name == GRID_SCREEN_TYPE_NAME
                && domain.version == GRID_SCREEN_VERSION =>
        {
            decode_snapshot(&domain.payload).ok()?
        }
        _ => return None,
    };
    let title = match object.fields.get("title") {
        Some(Node::String(title)) if title_is_valid(title) => title.clone(),
        _ => return None,
    };
    let mouse_mode = match object.fields.get("mouse_mode") {
        Some(Node::String(mode)) if mouse_mode_is_valid(mode) => mode.clone(),
        _ => return None,
    };
    let (epoch, oldest_seq, next_seq) = match object.fields.get("scrollback_meta") {
        Some(Node::Object(meta)) => meta_fields(meta)?,
        _ => return None,
    };
    TerminalState::try_new(snapshot, title, mouse_mode, epoch, oldest_seq, next_seq).ok()
}

fn meta_fields(object: &ObjectNode) -> Option<(u64, u64, u64)> {
    if object.type_name != SCROLLBACK_META_TYPE_NAME || object.fields.len() != 3 {
        return None;
    }
    let epoch = meta_integer(object.fields.get("epoch")?)?;
    let oldest_seq = meta_integer(object.fields.get("oldest_seq")?)?;
    let next_seq = meta_integer(object.fields.get("next_seq")?)?;
    Some((epoch, oldest_seq, next_seq))
}

fn meta_integer(node: &Node) -> Option<u64> {
    let Node::Number(number) = node else {
        return None;
    };
    let value = number.get();
    if !value.is_finite() || value.fract() != 0.0 || value < 0.0 {
        return None;
    }
    let max = MAX_META_INTEGER as f64;
    if value > max {
        return None;
    }
    Some(value as u64)
}

fn number_node(value: u64) -> Node {
    Node::number(value as f64).unwrap_or(Node::Null)
}

fn title_is_valid(title: &str) -> bool {
    title.len() <= MAX_TITLE_BYTES
        && !title
            .chars()
            .any(|ch| ch.is_control() || ('\u{80}'..='\u{9f}').contains(&ch))
}

fn mouse_mode_is_valid(mode: &str) -> bool {
    MOUSE_MODES.contains(&mode)
}

struct TerminalObjectSchema;

impl ObjectSchema for TerminalObjectSchema {
    fn type_name(&self) -> &'static str {
        TERMINAL_TYPE_NAME
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("screen", FieldType::Required(NodeKind::Domain)),
            ("title", FieldType::Required(NodeKind::String)),
            ("mouse_mode", FieldType::Required(NodeKind::String)),
            ("scrollback_meta", FieldType::Required(NodeKind::Object)),
        ]
    }
}

struct ScrollbackMetaSchema;

impl ObjectSchema for ScrollbackMetaSchema {
    fn type_name(&self) -> &'static str {
        SCROLLBACK_META_TYPE_NAME
    }

    fn fields(&self) -> &'static [(&'static str, FieldType)] {
        &[
            ("epoch", FieldType::Required(NodeKind::Number)),
            ("oldest_seq", FieldType::Required(NodeKind::Number)),
            ("next_seq", FieldType::Required(NodeKind::Number)),
        ]
    }
}

struct TerminalStreamValidator;

impl StreamValidator for TerminalStreamValidator {
    fn validate(&self, root: &Node) -> bool {
        state_from_node(root).is_some()
    }
}
