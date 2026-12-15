//! Runtime construction failures.

use lattice_app_host::AppHostError;
use thiserror::Error;

/// Failure to build a [`crate::WorkerRuntime`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RuntimeError {
    /// The app host failed to register `/instances`, `/workspace`, or
    /// `/projects`.
    #[error("app host failure: {0}")]
    Host(#[from] AppHostError),
    /// The random source failed to draw a stream incarnation (SP-73).
    #[error("the random source failed")]
    Entropy,
    /// The loaded workspace store tree does not parse into the typed
    /// workspace model. Unreachable past `WorkspaceStore::load`, which
    /// validates the whole tree; the variant exists so construction never
    /// silently discards a store (WST-6).
    #[error("the workspace store tree does not parse")]
    WorkspaceTree,
    /// The process daemon socket was unreachable or its handshake or startup
    /// journal read failed (LD-28).
    #[error("process daemon unavailable: {0}")]
    Proc(String),
}

impl RuntimeError {
    /// Stable machine-readable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::Entropy => "app_runtime.entropy",
            Self::WorkspaceTree => "app_runtime.workspace_tree",
            Self::Proc(_) => "latticed.proc",
        }
    }
}

#[cfg(test)]
mod tests {
    use lattice_app_host::AppHostError;

    use super::RuntimeError;

    #[test]
    fn codes_are_stable() {
        assert_eq!(RuntimeError::Entropy.code(), "app_runtime.entropy");
        let host = AppHostError::ReservedStream {
            name: "/instances".to_owned(),
        };
        assert_eq!(RuntimeError::from(host).code(), "app_host.reserved_stream");
    }
}
