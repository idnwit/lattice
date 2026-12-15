//! Stable client failure taxonomy.

use std::io;

use lattice_proc_ipc::ErrorCode;
use lattice_proc_wire::FrameError;
use thiserror::Error;

/// Failure of a local `latticed-proc` client operation.
#[derive(Debug, Error)]
pub enum ClientError {
    /// A socket or file-system operation failed.
    #[error("{op}: {source}")]
    Io {
        /// Operation name.
        op: &'static str,
        /// Underlying I/O failure.
        #[source]
        source: io::Error,
    },
    /// The server refused or malformed the `Hello` handshake.
    #[error("latticed-proc handshake failed")]
    Handshake,
    /// A frame or reply failed wire decoding.
    #[error("protocol error: {0}")]
    Protocol(#[source] FrameError),
    /// The daemon answered `Error{code, msg}`.
    #[error("daemon error {}: {msg}", code.code())]
    Daemon {
        /// Wire error code.
        code: ErrorCode,
        /// Stable daemon detail string.
        msg: String,
    },
    /// A request deadline elapsed.
    #[error("latticed-proc request timed out")]
    Timeout,
    /// The peer closed the socket.
    #[error("latticed-proc connection closed")]
    Closed,
    /// The bounded pending-event queue is full.
    #[error("latticed-proc event queue is full")]
    EventBufferFull,
    /// The server sent a reply that does not match the request.
    #[error("unexpected latticed-proc reply")]
    UnexpectedReply,
}

impl ClientError {
    /// Stable machine-readable code for logs and test assertions.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "proc_client.io",
            Self::Handshake => "proc_client.handshake",
            Self::Protocol(_) => "proc_client.protocol",
            Self::Daemon { .. } => "proc_client.daemon",
            Self::Timeout => "proc_client.timeout",
            Self::Closed => "proc_client.closed",
            Self::EventBufferFull => "proc_client.event_buffer_full",
            Self::UnexpectedReply => "proc_client.unexpected_reply",
        }
    }

    pub(crate) fn io(op: &'static str, source: io::Error) -> Self {
        Self::Io { op, source }
    }
}
