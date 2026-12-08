use bytes::Bytes;
use lattice_link_contract::FailKind;
use std::net::SocketAddr;
use std::time::Duration;

/// Inputs to the sans-IO hybrid engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HybridInput {
    /// A raw datagram arrived.
    Datagram {
        /// Source endpoint.
        from: SocketAddr,
        /// Raw datagram bytes.
        bytes: Bytes,
    },
    /// An outbound raw datagram failed.
    SendFailed {
        /// Destination endpoint.
        to: SocketAddr,
        /// Failure class.
        kind: FailKind,
    },
    /// A timer expired.
    Timer {
        /// Current monotonic time.
        now: Duration,
    },
    /// OS networking changed.
    NetworkChanged {
        /// Current monotonic time.
        now: Duration,
    },
    /// Local interface addresses changed.
    LocalAddrs(Vec<SocketAddr>),
}
