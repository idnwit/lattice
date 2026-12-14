use lattice_link_contract::{LinkError, LinkIoError};
use lattice_pairing::PairingError;
use lattice_reliable_contract::ReliableError;

/// Runtime construction or shutdown failure.
///
/// Pairing failures keep their original stable error classes through the
/// transparent source value; this crate adds no product daemon error taxonomy.
#[derive(Debug, thiserror::Error)]
pub enum NodeError {
    /// Pairing configuration or identity loading failed.
    #[error(transparent)]
    Pairing(#[from] PairingError),
    /// Binding or operating the UDP socket failed during startup.
    #[error("udp startup failed: {0}")]
    Udp(#[from] LinkIoError),
    /// Installing a validated startup pin or chain failed.
    #[error("startup connectivity install failed: {0}")]
    StartupLink(#[from] LinkError),
    /// QUIC identity or transport construction failed.
    #[error("reliable transport startup failed: {0}")]
    Reliable(#[from] ReliableError),
    /// Operating-system entropy needed at startup was unavailable.
    #[error("operating-system entropy unavailable: {0}")]
    Entropy(String),
    /// Spawning the owner thread failed.
    #[error("node owner thread spawn failed: {0}")]
    Spawn(std::io::Error),
    /// The owner thread exited by panic or could not be joined cleanly.
    #[error("node owner thread did not join cleanly")]
    OwnerJoin,
    /// Testkit serving could not take the already-taken inbound stream.
    #[error("node inbound stream already taken")]
    IncomingTaken,
}

/// Failure to accept one live-pin command.
///
/// `Ok` from the operation means the bounded owner queue accepted the command,
/// not that the owner has already applied it. Status snapshots expose
/// connectivity changes, not command application itself. Pairing payload and
/// role validation stay in the pairing crate; this error reports only
/// defensive command-boundary rejection and submission backpressure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LivePinError {
    /// The peer identity fails the connectivity CX-44 validity rules.
    #[error("invalid peer identity")]
    InvalidPeer,
    /// The peer is the local node identity.
    #[error("cannot live-pin the local node")]
    SelfPeer,
    /// The bounded live-pin command queue is full.
    #[error("live-pin command queue is full")]
    Full,
    /// The node owner has already stopped.
    #[error("node is shut down")]
    Closed,
}

impl LivePinError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidPeer => "link.invalid_peer",
            Self::SelfPeer => "node.self_peer",
            Self::Full => "node.live_pin_queue_full",
            Self::Closed => "node.closed",
        }
    }
}

/// Failure of one deadline-aware node operation.
///
/// A deadline is a caller-local wait bound. When it elapses the pending future
/// is dropped; it is not a protocol cancellation by itself, and an already
/// queued read may still consume later bytes inside the transport. The intended
/// probe pattern is to avoid reusing a timed-out stream or channel, closing the
/// connection or shutting down the short-lived probe instead.
#[derive(Debug, thiserror::Error)]
pub enum NodeOpError {
    /// The underlying RPC operation failed.
    #[error(transparent)]
    Rpc(#[from] lattice_rpc::RpcError),
    /// The caller-provided deadline elapsed before the operation completed.
    #[error("node operation deadline elapsed")]
    Deadline,
    /// The single-consumer inbound stream was already taken.
    #[error("inbound stream already taken")]
    Taken,
}
