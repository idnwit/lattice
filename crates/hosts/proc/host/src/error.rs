//! Process host adapter errors.

use lattice_proc_client::ClientError;
use lattice_wasm_runtime::ProcessError;
use thiserror::Error;

/// Failure to configure or connect a process host adapter or service.
#[derive(Debug, Error)]
pub enum ProcHostError {
    /// The daemon client failed to connect, encode, or read.
    #[error("process daemon client: {0}")]
    Client(#[source] ClientError),
    /// A host configuration value violates process rules.
    #[error("process host configuration rejected: {0}")]
    Config(ProcessError),
    /// A subscription or close worker thread could not be spawned.
    #[error("process host thread spawn failed: {0}")]
    Thread(#[source] std::io::Error),
    /// A retained journal snapshot timed out or could not be read.
    #[error("process journal snapshot failed")]
    Snapshot,
}

impl ProcHostError {
    /// Stable machine-readable code for logs and startup failures.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Client(error) => error.code(),
            Self::Config(_) => "proc_host.config",
            Self::Thread(_) => "proc_host.thread",
            Self::Snapshot => "proc_host.snapshot",
        }
    }
}
