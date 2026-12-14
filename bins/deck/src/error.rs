//! Stable exit classes and startup failures of the deck.
//!
//! The deck has no dedicated operations spec; its codes follow the binary
//! conventions of `latticed` and `lattice-relay`: `<component>.usage`,
//! `<component>.role`, `<component>.bind`, and `<component>.io`, while
//! pairing and config failures keep their PAIR classes.

use std::fmt;

use lattice_node::NodeError;
use lattice_pairing::PairingError;

/// One fatal deck failure: a stable `code` and operator-facing text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeckError {
    code: &'static str,
    message: String,
}

impl DeckError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Argument, data-dir, or worker-selection error (`deck.usage`).
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new("deck.usage", message)
    }

    /// The config role is not `"deck"` (`deck.role`).
    pub(crate) fn role() -> Self {
        Self::new(
            "deck.role",
            "config.toml is not a deck config: [node] role must be \"deck\"",
        )
    }

    /// Log, node, host, or other fatal I/O failure (`deck.io`).
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("deck.io", message)
    }

    /// A config or identity failure keeps its PAIR class.
    pub(crate) fn pairing(error: &PairingError) -> Self {
        Self::new(error.code(), error.to_string())
    }

    /// A node start failure: PAIR classes pass through, a socket that cannot
    /// be bound is `deck.bind`, and the rest is `deck.io`.
    pub(crate) fn node(error: NodeError) -> Self {
        match error {
            NodeError::Pairing(error) => Self::pairing(&error),
            NodeError::Udp(error) => Self::new("deck.bind", error.to_string()),
            other => Self::io(other.to_string()),
        }
    }

    /// Stable machine-readable class.
    pub(crate) const fn code(&self) -> &'static str {
        self.code
    }

    /// Operator-facing diagnostic text; not part of the stable contract.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for DeckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DeckError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_exact() {
        let cases = [
            (DeckError::usage("u"), "deck.usage"),
            (DeckError::role(), "deck.role"),
            (DeckError::io("i"), "deck.io"),
            (DeckError::node(NodeError::OwnerJoin), "deck.io"),
            (
                DeckError::pairing(&PairingError::ConfigParse),
                "config.parse",
            ),
            (
                DeckError::node(NodeError::Pairing(PairingError::IdentityCorrupt)),
                "identity.corrupt",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "case={code}");
        }
    }
}
