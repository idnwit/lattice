use crate::types::{CallId, Contact, LinkStatus, NodeId};
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

/// Inputs a peer-link owner can deliver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkInput {
    /// The raw link may have input or become writable.
    IoReady,
    /// A timer deadline expired.
    Timer,
    /// The OS network configuration changed.
    NetworkChanged,
    /// Current local interface addresses.
    LocalAddrs(Vec<SocketAddr>),
}

/// Outputs produced by the peer-link engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkOutput {
    /// Authenticated peer datagram bytes for upper layers.
    Datagram {
        /// Peer identity.
        peer: NodeId,
        /// Datagram bytes.
        bytes: Bytes,
    },
    /// Peer health changed.
    Status {
        /// Peer identity.
        peer: NodeId,
        /// New health state.
        status: LinkStatus,
    },
    /// A dial/open request completed.
    Dial {
        /// Call identifier.
        call: CallId,
        /// Peer identity.
        peer: NodeId,
        /// Completion result.
        result: Result<(), LinkError>,
    },
    /// Local link processing failed outside one send call.
    Error {
        /// Failure class.
        error: LinkError,
    },
}

/// Peer-link errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The peer is unknown to this link.
    #[error("no peer")]
    NoPeer,
    /// The peer has no confirmed control session.
    #[error("no session")]
    NoSession,
    /// The link is closed.
    #[error("link closed")]
    Closed,
    /// Randomness or entropy generation failed.
    #[error("entropy unavailable")]
    Entropy,
    /// Underlying datagram I/O failed.
    #[error("link io failed")]
    Io,
    /// The outbound queue is full; retry later.
    #[error("link would block")]
    WouldBlock,
    /// This part of the greenfield skeleton is not implemented yet.
    #[error("unimplemented")]
    Unimplemented,
}

impl LinkError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoPeer => "link.no_peer",
            Self::NoSession => "link.no_session",
            Self::Closed => "link.closed",
            Self::Entropy => "link.entropy",
            Self::Io => "link.io",
            Self::WouldBlock => "link.would_block",
            Self::Unimplemented => "link.unimplemented",
        }
    }
}

/// Authenticated peer-keyed datagram service used by reliable transports.
pub trait PeerLink: Send {
    /// Local node identity.
    fn local_id(&self) -> NodeId;

    /// Delivers one owner input.
    fn handle(&mut self, now: Duration, wall_ms: u64, input: LinkInput);

    /// Takes the next peer-link output.
    fn poll_output(&mut self) -> Option<LinkOutput>;

    /// Starts or refreshes a peer association.
    fn open(
        &mut self,
        now: Duration,
        wall_ms: u64,
        peer: NodeId,
        contact: Contact,
    ) -> Result<CallId, LinkError>;

    /// Sends one raw upper-layer datagram to a peer.
    fn send(
        &mut self,
        now: Duration,
        wall_ms: u64,
        peer: NodeId,
        bytes: &[u8],
    ) -> Result<(), LinkError>;

    /// Next monotonic deadline the owner should wait for.
    fn deadline(&self) -> Option<Duration>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_error_codes_are_stable() {
        assert_eq!(LinkError::NoPeer.code(), "link.no_peer", "case=no_peer");
        assert_eq!(
            LinkError::Unimplemented.code(),
            "link.unimplemented",
            "case=unimplemented"
        );
    }
}
