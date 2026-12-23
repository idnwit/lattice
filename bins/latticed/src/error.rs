//! The exit classes of LD-16, LD-17, and LD-20.

use lattice_node::{ControlError, NodeError};
use lattice_pairing::PairingError;

/// One fatal `latticed` failure: a stable `code` and operator-facing text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DaemonError {
    code: &'static str,
    message: String,
}

impl DaemonError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// Stable machine-readable class.
    pub(crate) const fn code(&self) -> &'static str {
        self.code
    }

    /// Operator-facing diagnostic text, not part of the stable contract.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// Argument grammar or value error.
    pub(crate) fn usage(message: impl Into<String>) -> Self {
        Self::new("latticed.usage", message)
    }

    /// The config role is not `"worker"` (LD-3).
    pub(crate) fn role() -> Self {
        Self::new("latticed.role", "the config role is not \"worker\"")
    }

    /// A durable store failed to load at start (LD-15).
    pub(crate) fn store(message: impl Into<String>) -> Self {
        Self::new("latticed.store", message)
    }

    /// A configured project root fails to resolve to an existing directory
    /// at start (FSR-3).
    pub(crate) fn roots() -> Self {
        Self::new(
            "latticed.roots",
            "a configured project root does not resolve to an existing directory",
        )
    }

    /// Log, socket, or other fatal I/O failure.
    pub(crate) fn io(message: impl Into<String>) -> Self {
        Self::new("latticed.io", message)
    }

    /// Process daemon socket unreachable or handshake failed at start
    /// (LD-28).
    pub(crate) fn proc(message: impl Into<String>) -> Self {
        Self::new("latticed.proc", message)
    }

    /// A config or identity failure keeps its PAIR class (LD-17).
    pub(crate) fn pairing(error: &PairingError) -> Self {
        Self::new(error.code(), error.to_string())
    }

    /// The data dir lock or control socket failed: a data dir in use is
    /// `node.in_use` (LD-17) and the rest is `latticed.io`.
    pub(crate) fn control(error: &ControlError) -> Self {
        match error {
            ControlError::InUse => Self::new("node.in_use", error.to_string()),
            other => Self::io(other.to_string()),
        }
    }

    /// A node start failure: PAIR classes pass through, a socket that cannot
    /// be bound is `latticed.bind`, and the rest is `latticed.io`.
    pub(crate) fn node(error: NodeError) -> Self {
        match error {
            NodeError::Pairing(error) => Self::pairing(&error),
            NodeError::Udp(error) => Self::new("latticed.bind", error.to_string()),
            other => Self::io(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_exact() {
        let cases = [
            (DaemonError::usage("u"), "latticed.usage"),
            (DaemonError::role(), "latticed.role"),
            (DaemonError::store("s"), "latticed.store"),
            (DaemonError::roots(), "latticed.roots"),
            (DaemonError::io("i"), "latticed.io"),
            (DaemonError::proc("p"), "latticed.proc"),
            (DaemonError::node(NodeError::OwnerJoin), "latticed.io"),
            (DaemonError::control(&ControlError::InUse), "node.in_use"),
            (
                DaemonError::control(&ControlError::PathTooLong),
                "latticed.io",
            ),
            (
                DaemonError::node(NodeError::Pairing(PairingError::IdentityCorrupt)),
                "identity.corrupt",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code, "case={code}");
        }
    }
}
