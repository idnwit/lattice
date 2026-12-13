//! Runtime construction failures.

use lattice_app_host::AppHostError;
use thiserror::Error;

/// Failure to build a [`crate::WorkerRuntime`].
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RuntimeError {
    /// The app host failed to register `/instances` or `/workspace`.
    #[error("app host failure: {0}")]
    Host(#[from] AppHostError),
    /// The operating-system random source failed to draw the `/workspace`
    /// incarnation (SP-73).
    #[error("the random source failed")]
    Entropy,
}

impl RuntimeError {
    /// Stable machine-readable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Host(error) => error.code(),
            Self::Entropy => "app_runtime.entropy",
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
