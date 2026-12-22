use std::collections::BTreeMap;

use lattice_sync_state::{
    DomainNode, FieldType, Node, NodeKind, ObjectNode, ObjectSchema, Registry, StreamValidator,
    decode_node, encode_node,
};
use lattice_terminal_grid::{
    GRID_SCREEN_V2_VERSION, Snapshot, decode_snapshot, encode_snapshot, grid_screen_domain_v2,
};

use crate::error::TermError;

/// Terminal instance-state object type name.
pub const TERMINAL_TYPE_NAME: &str = "terminal_state";
/// Scrollback metadata object type name.
pub const SCROLLBACK_META_TYPE_NAME: &str = "terminal_scrollback_meta";
/// GridScreen domain type name.
pub const GRID_SCREEN_TYPE_NAME: &str = "dev.lattice.terminal.grid_screen";
/// GridScreen domain version.
pub const GRID_SCREEN_VERSION: u32 = GRID_SCREEN_V2_VERSION;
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
    alternate_screen: bool,
    wrapped_rows: String,
    clipboard_seq: u64,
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
        let wrapped_rows = "0".repeat(snapshot.size().rows() as usize);
        let state = Self {
            alternate_screen: false,
            wrapped_rows,
            clipboard_seq: 0,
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

    /// Sets the screen flags and clipboard sequence of the shown screen.
    ///
    /// # Errors
    ///
    /// [`TermError::InvalidState`] for a flag string that does not match the
    /// screen rows, or an out-of-range sequence.
    pub(crate) fn with_screen_flags(
        mut self,
        alternate_screen: bool,
        wrapped_rows: String,
        clipboard_seq: u64,
    ) -> Result<Self, TermError> {
        self.alternate_screen = alternate_screen;
        self.wrapped_rows = wrapped_rows;
        self.clipboard_seq = clipboard_seq;
        if self.is_valid() {
            Ok(self)
        } else {
            Err(TermError::InvalidState)
        }
    }

    fn is_valid(&self) -> bool {
        title_is_valid(&self.title)
            && mouse_mode_is_valid(&self.mouse_mode)
            && wrapped_rows_are_valid(&self.wrapped_rows, self.snapshot.size().rows())
            && self.clipboard_seq <= MAX_META_INTEGER
            && self.meta_valid()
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

    /// Whether the alternate screen is shown.
    pub const fn alternate_screen(&self) -> bool {
        self.alternate_screen
    }

    /// One `0` or `1` per screen row; `1` marks an auto-wrapped row.
    pub fn wrapped_rows(&self) -> &str {
        &self.wrapped_rows
    }

    /// Whether screen row `row` auto-wrapped into the next.
    pub fn wrapped(&self, row: usize) -> bool {
        self.wrapped_rows.as_bytes().get(row) == Some(&b'1')
    }

    /// Count of accepted clipboard writes.
    pub const fn clipboard_seq(&self) -> u64 {
        self.clipboard_seq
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
        fields.insert(
            "alternate_screen".to_owned(),
            Node::Bool(self.alternate_screen),
        );
        fields.insert("wrapped_rows".to_owned(), Node::string(&self.wrapped_rows));
        fields.insert("clipboard_seq".to_owned(), number_node(self.clipboard_seq));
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
        .with_domain(grid_screen_domain_v2())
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
    if object.type_name != TERMINAL_TYPE_NAME {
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
    let state =
        TerminalState::try_new(snapshot, title, mouse_mode, epoch, oldest_seq, next_seq).ok()?;
    with_screen_fields(state, object)
}

/// TS-1, TS-2: all three screen fields, or the four fields of an old runner.
fn with_screen_fields(state: TerminalState, object: &ObjectNode) -> Option<TerminalState> {
    let fields = &object.fields;
    let alternate = fields.get("alternate_screen");
    let wrapped = fields.get("wrapped_rows");
    let clipboard = fields.get("clipboard_seq");
    match (alternate, wrapped, clipboard) {
        (None, None, None) if fields.len() == 4 => Some(state),
        (Some(Node::Bool(alternate)), Some(Node::String(wrapped)), Some(clipboard))
            if fields.len() == 7 =>
        {
            let seq = meta_integer(clipboard)?;
            state
                .with_screen_flags(*alternate, wrapped.clone(), seq)
                .ok()
        }
        _ => None,
    }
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

pub(crate) fn number_node(value: u64) -> Node {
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

fn wrapped_rows_are_valid(wrapped: &str, rows: u32) -> bool {
    wrapped.len() == rows as usize && wrapped.bytes().all(|flag| matches!(flag, b'0' | b'1'))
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
            ("alternate_screen", FieldType::Optional(NodeKind::Bool)),
            ("wrapped_rows", FieldType::Optional(NodeKind::String)),
            ("clipboard_seq", FieldType::Optional(NodeKind::Number)),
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
