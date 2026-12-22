use lattice_input_events::{KeyName, MouseAction, MouseButton};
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

pub(crate) fn encode_value<T: Serialize>(value: &T) -> Vec<u8> {
    postcard::to_allocvec(value).unwrap_or_default()
}

pub(crate) fn decode_exact<T>(bytes: &[u8]) -> Result<T, TermError>
where
    T: DeserializeOwned + Serialize,
{
    let value: T = postcard::from_bytes(bytes).map_err(|_| TermError::BadRequest)?;
    if encode_value(&value) != bytes {
        return Err(TermError::BadRequest);
    }
    Ok(value)
}
