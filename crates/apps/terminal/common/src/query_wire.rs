//! Canonical wire records of the read-only queries, per
//! `docs/specs/apps/01-terminal-shell-rpc.md`.

use lattice_terminal_emulator::ScrollbackRow;
use lattice_terminal_grid::Row;
use serde::{Deserialize, Serialize};

use crate::error::TermError;
use crate::rpc::{decode_exact, encode_value};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireTermError {
    /// The shell has exited.
    NoShell,
    /// A size is out of range.
    BadSize,
    /// The scrollback epoch is stale.
    BadEpoch,
    /// The request is invalid.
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

/// One wire `ScrollbackRow`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRow {
    /// Stable sequence number.
    pub seq: u64,
    /// Canonical row.
    pub row: Row,
    /// Column count at which the row auto-wrapped into the next, or `0`.
    pub wrap_width: u32,
}

/// Canonical `ScrollbackPage` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScrollbackPage {
    /// Rows in ascending sequence order.
    pub rows: Vec<PageRow>,
    /// Whether an older row remains.
    pub has_more: bool,
}

/// Canonical `ScrollbackResult` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollbackResult {
    /// A page of rows.
    Ok(ScrollbackPage),
    /// The query failed.
    Error(WireTermError),
}

/// Canonical `ClipboardTextRequest` payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardTextRequest {
    /// The clipboard sequence whose text is wanted.
    pub seq: u64,
}

/// Canonical `ClipboardTextResult` payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardTextResult {
    /// The stored text.
    Ok(String),
    /// The query failed.
    Error(WireTermError),
}

impl ScrollbackResult {
    /// Decodes one canonical payload.
    ///
    /// # Errors
    ///
    /// [`TermError::BadRequest`] for malformed or non-canonical bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, TermError> {
        decode_exact(bytes)
    }
}

impl ClipboardTextRequest {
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

impl ClipboardTextResult {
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

/// Encodes a successful `ScrollbackResult::ok` payload.
pub fn encode_scrollback_ok(rows: &[ScrollbackRow], has_more: bool) -> Vec<u8> {
    let wire = ScrollbackResult::Ok(ScrollbackPage {
        rows: rows
            .iter()
            .map(|row| PageRow {
                seq: row.seq(),
                row: row.row().clone(),
                wrap_width: row.wrap_width(),
            })
            .collect(),
        has_more,
    });
    encode_value(&wire)
}

/// Encodes a `ScrollbackResult::error` payload.
pub fn encode_scrollback_error(error: TermError) -> Vec<u8> {
    encode_value(&ScrollbackResult::Error(error.into()))
}
