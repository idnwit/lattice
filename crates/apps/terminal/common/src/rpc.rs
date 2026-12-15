use lattice_input_events::{KeyName, MouseAction, MouseButton};
use lattice_terminal_emulator::ScrollbackRow;
use lattice_terminal_grid::Row;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::error::TermError;

/// Key action of a terminal key request (`0..=2` appended).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyAction {
    /// Initial key down.
    Press,
    /// Host auto-repeat.
    Repeat,
    /// Key release; encodes zero bytes.
    Release,
}

/// Canonical `TermKeyRequest` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermKeyRequest {
    name: KeyName,
    action: KeyAction,
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
}

impl TermKeyRequest {
    /// Builds a key request.
    pub fn new(
        name: KeyName,
        action: KeyAction,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) -> Self {
        Self {
            name,
            action,
            shift,
            ctrl,
            alt,
            meta,
        }
    }

    /// Key identity.
    pub const fn name(&self) -> &KeyName {
        &self.name
    }

    /// Key action.
    pub const fn action(&self) -> KeyAction {
        self.action
    }

    /// Independent modifier flags in `shift, ctrl, alt, meta` order.
    pub const fn modifiers(&self) -> (bool, bool, bool, bool) {
        (self.shift, self.ctrl, self.alt, self.meta)
    }

    /// Encodes the payload canonically.
    pub fn encode(&self) -> Vec<u8> {
        encode_value(self)
    }

    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

/// Canonical `TermPasteRequest` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermPasteRequest {
    text: String,
}

impl TermPasteRequest {
    /// Builds a paste request.
    pub fn new(text: String) -> Self {
        Self { text }
    }

    /// Pasted text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Encodes the payload canonically.
    pub fn encode(&self) -> Vec<u8> {
        encode_value(self)
    }

    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

/// Canonical `TermMouseRequest` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermMouseRequest {
    action: MouseAction,
    button: MouseButton,
    col: u32,
    row: u32,
    shift: bool,
    ctrl: bool,
    alt: bool,
    meta: bool,
}

impl TermMouseRequest {
    /// Builds a mouse request.
    #[expect(
        clippy::too_many_arguments,
        reason = "constructor mirrors the canonical TermMouseRequest field order"
    )]
    pub const fn new(
        action: MouseAction,
        button: MouseButton,
        col: u32,
        row: u32,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) -> Self {
        Self {
            action,
            button,
            col,
            row,
            shift,
            ctrl,
            alt,
            meta,
        }
    }

    /// Pointer action.
    pub const fn action(&self) -> MouseAction {
        self.action
    }

    /// Button.
    pub const fn button(&self) -> MouseButton {
        self.button
    }

    /// Zero-based column.
    pub const fn col(&self) -> u32 {
        self.col
    }

    /// Zero-based row.
    pub const fn row(&self) -> u32 {
        self.row
    }

    /// Independent modifier flags in `shift, ctrl, alt, meta` order.
    pub const fn modifiers(&self) -> (bool, bool, bool, bool) {
        (self.shift, self.ctrl, self.alt, self.meta)
    }

    /// Encodes the payload canonically.
    pub fn encode(&self) -> Vec<u8> {
        encode_value(self)
    }

    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

/// Canonical `TermResizeRequest` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermResizeRequest {
    cols: u32,
    rows: u32,
}

impl TermResizeRequest {
    /// Builds a resize request.
    pub const fn new(cols: u32, rows: u32) -> Self {
        Self { cols, rows }
    }

    /// Column count.
    pub const fn cols(&self) -> u32 {
        self.cols
    }

    /// Row count.
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Encodes the payload canonically.
    pub fn encode(&self) -> Vec<u8> {
        encode_value(self)
    }

    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

/// Canonical `ScrollbackBeforeRequest` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollbackBeforeRequest {
    epoch: u64,
    before_seq: u64,
    limit: u32,
}

impl ScrollbackBeforeRequest {
    /// Builds a scrollback page request.
    pub const fn new(epoch: u64, before_seq: u64, limit: u32) -> Self {
        Self {
            epoch,
            before_seq,
            limit,
        }
    }

    /// Requested epoch.
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Exclusive upper sequence bound.
    pub const fn before_seq(&self) -> u64 {
        self.before_seq
    }

    /// Maximum rows to return.
    pub const fn limit(&self) -> u32 {
        self.limit
    }

    /// Encodes the payload canonically.
    pub fn encode(&self) -> Vec<u8> {
        encode_value(self)
    }

    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

/// Terminal error values in query result encoding (`0..=3`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
enum WireTermError {
    NoShell,
    BadSize,
    BadEpoch,
    BadRequest,
}

impl From<TermError> for WireTermError {
    fn from(error: TermError) -> Self {
        match error {
            TermError::NoShell => Self::NoShell,
            TermError::BadSize => Self::BadSize,
            TermError::BadEpoch => Self::BadEpoch,
            TermError::BadRequest | TermError::InvalidState => Self::BadRequest,
        }
    }
}

#[derive(Serialize)]
struct WireScrollbackRow {
    seq: u64,
    row: Row,
}

#[derive(Serialize)]
struct WireScrollbackPage {
    rows: Vec<WireScrollbackRow>,
    has_more: bool,
}

#[derive(Serialize)]
enum WireScrollbackResult {
    Ok(WireScrollbackPage),
    Error(WireTermError),
}

/// Encodes a successful `ScrollbackResult::ok` payload.
pub fn encode_scrollback_ok(rows: &[ScrollbackRow], has_more: bool) -> Vec<u8> {
    let wire = WireScrollbackResult::Ok(WireScrollbackPage {
        rows: rows
            .iter()
            .map(|row| WireScrollbackRow {
                seq: row.seq(),
                row: row.row().clone(),
            })
            .collect(),
        has_more,
    });
    encode_value(&wire)
}

/// Encodes a `ScrollbackResult::error` payload.
pub fn encode_scrollback_error(error: TermError) -> Vec<u8> {
    encode_value(&WireScrollbackResult::Error(error.into()))
}

fn encode_value<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).unwrap_or_default()
}

fn decode_exact<T>(bytes: &[u8]) -> Result<T, TermError>
where
    T: DeserializeOwned + Serialize,
{
    let value: T = postcard::from_bytes(bytes).map_err(|_| TermError::BadRequest)?;
    if encode_value(&value) != bytes {
        return Err(TermError::BadRequest);
    }
    Ok(value)
}
