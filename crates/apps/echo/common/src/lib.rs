//! Pure echo app state: bounded tail of process output plus counters.

use std::collections::BTreeMap;
use std::fmt;

use lattice_sync_state::{Node, Registry, decode_node, encode_node};

/// Largest retained output text in UTF-8 bytes; the tail is kept.
pub const MAX_TEXT_BYTES: usize = 8192;
/// Spawn template name declared in the package manifest.
pub const SPAWN_TEMPLATE: &str = "echo";
/// Intent action that writes payload bytes to the process.
pub const SEND_METHOD: &str = "send";

/// Why echo state handling failed.
#[derive(Debug)]
pub enum EchoError {
    /// State bytes are not a valid echo state node.
    InvalidState,
    /// The process capability call failed.
    Proc,
    /// The intent method or init params are invalid.
    BadRequest,
}

impl fmt::Display for EchoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::InvalidState => "invalid echo state",
            Self::Proc => "echo process failed",
            Self::BadRequest => "bad echo request",
        };
        f.write_str(text)
    }
}

/// Validated echo app state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EchoState {
    /// Lossy UTF-8 tail of received output.
    pub text: String,
    /// Total output bytes received.
    pub bytes: u64,
    /// Whether the process exited.
    pub exited: bool,
}

impl EchoState {
    /// Appends one output chunk, keeping at most [`MAX_TEXT_BYTES`] of tail.
    pub fn append(&mut self, chunk: &[u8]) {
        self.bytes = self.bytes.saturating_add(chunk.len() as u64);
        self.text.push_str(&String::from_utf8_lossy(chunk));
        if self.text.len() > MAX_TEXT_BYTES {
            let excess = self.text.len() - MAX_TEXT_BYTES;
            let mut cut = 0;
            while cut < excess {
                cut += self.text[cut..].chars().next().map_or(1, char::len_utf8);
            }
            self.text.drain(..cut);
        }
    }

    /// The complete root state node.
    pub fn to_node(&self) -> Node {
        let entries = BTreeMap::from([
            (
                "bytes".to_owned(),
                Node::number(self.bytes as f64).unwrap_or(Node::Null),
            ),
            ("exited".to_owned(), Node::Bool(self.exited)),
            ("text".to_owned(), Node::string(&self.text)),
        ]);
        Node::Map(entries)
    }

    /// Canonical committed state bytes.
    pub fn encode(&self) -> Vec<u8> {
        encode_node(&self.to_node())
    }

    /// Decodes and validates canonical state bytes.
    ///
    /// # Errors
    ///
    /// [`EchoError::InvalidState`] for malformed or invalid bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, EchoError> {
        let Ok(Node::Map(entries)) = decode_node(bytes, &Registry::new()) else {
            return Err(EchoError::InvalidState);
        };
        if entries.len() != 3 {
            return Err(EchoError::InvalidState);
        }
        let text = match entries.get("text") {
            Some(Node::String(text)) if text.len() <= MAX_TEXT_BYTES => text.clone(),
            _ => return Err(EchoError::InvalidState),
        };
        let bytes = match entries.get("bytes") {
            Some(Node::Number(number)) => {
                let value = number.get();
                if !value.is_finite() || value.fract() != 0.0 || value < 0.0 {
                    return Err(EchoError::InvalidState);
                }
                value as u64
            }
            _ => return Err(EchoError::InvalidState),
        };
        let exited = match entries.get("exited") {
            Some(Node::Bool(exited)) => *exited,
            _ => return Err(EchoError::InvalidState),
        };
        Ok(Self {
            text,
            bytes,
            exited,
        })
    }
}
