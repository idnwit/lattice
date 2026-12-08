use bytes::Bytes;
use std::net::SocketAddr;

/// One outbound raw datagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmit {
    to: SocketAddr,
    bytes: Bytes,
}

impl Transmit {
    /// Creates a datagram for `to`.
    #[must_use]
    pub fn new(to: SocketAddr, bytes: Bytes) -> Self {
        Self { to, bytes }
    }

    /// Destination endpoint.
    #[must_use]
    pub fn to(&self) -> SocketAddr {
        self.to
    }

    /// Datagram bytes.
    #[must_use]
    pub fn bytes(&self) -> &Bytes {
        &self.bytes
    }
}

/// Failure class of an outbound datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailKind {
    /// The endpoint or network is unreachable.
    Unreachable,
    /// Another send failure.
    Other,
}

/// One raw datagram-link event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatagramEvent {
    /// A datagram arrived.
    Datagram {
        /// Source endpoint.
        from: SocketAddr,
        /// Datagram bytes.
        bytes: Bytes,
    },
    /// An earlier send failed asynchronously.
    SendFailed {
        /// Destination endpoint.
        to: SocketAddr,
        /// Failure class.
        kind: FailKind,
    },
    /// The underlying link is writable after backpressure.
    Writable,
}

/// Result of a nonblocking send attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    /// The datagram was accepted by the underlying link.
    Sent,
    /// The underlying link is full and the caller must retry later.
    WouldBlock,
}

/// Raw datagram I/O errors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkIoError {
    /// The local link is closed.
    #[error("link closed")]
    Closed,
    /// The underlying I/O failed.
    #[error("link io error: {0}")]
    Io(String),
}

impl LinkIoError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Closed => "link.closed",
            Self::Io(_) => "link.io",
        }
    }
}

/// Raw endpoint-keyed datagram I/O.
///
/// Implementations are nonblocking and owned by exactly one driver.
pub trait DatagramIo {
    /// Local endpoint of this datagram link.
    fn local_addr(&self) -> SocketAddr;

    /// Takes the next input event without blocking.
    fn try_recv(&mut self) -> Result<Option<DatagramEvent>, LinkIoError>;

    /// Attempts to send one datagram without blocking.
    fn try_send(&mut self, transmit: &Transmit) -> Result<SendOutcome, LinkIoError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_error_codes_are_stable() {
        assert_eq!(LinkIoError::Closed.code(), "link.closed", "case=io_closed");
        assert_eq!(LinkIoError::Io("x".into()).code(), "link.io", "case=io");
    }
}
