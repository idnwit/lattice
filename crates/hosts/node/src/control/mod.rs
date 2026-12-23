//! The control socket of a running node.
//!
//! One request per connection: a line `<verb> <length>` and that many bytes of
//! payload, answered by lines. `invite` opens the worker's one-time invite:
//! `ok <payload>`, then `paired <peer_id> <name>`, `replaced`, or
//! `error <code>`. The invite ends when the client closes.

mod client;
mod request;
mod server;
mod socket;

pub use client::ControlClient;
pub(crate) use server::ControlServer;
pub use socket::{DataDirLock, NODE_SOCKET};

/// A control socket or data dir lock failure.
#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    /// Another process runs this data dir (PAIR-75).
    #[error("another process already runs this data dir")]
    InUse,
    /// The data dir path is too long for a Unix socket on this system.
    #[error("the data dir path is too long for its control socket")]
    PathTooLong,
    /// Socket or lock file I/O failed.
    #[error("control socket I/O failed: {0}")]
    Io(#[from] std::io::Error),
}

impl ControlError {
    /// Stable machine-readable error class.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InUse => "node.in_use",
            Self::PathTooLong => "node.socket_path",
            Self::Io(_) => "node.io",
        }
    }
}
