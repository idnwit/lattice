use bytes::Bytes;
use lattice_link_contract::{CallId, LinkError, LinkStatus, NodeId, Transmit};

/// Outputs from the sans-IO hybrid engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HybridOutput {
    /// Send raw bytes to an endpoint.
    Transmit(Transmit),
    /// Deliver an authenticated peer datagram upward.
    Datagram {
        /// Peer identity.
        peer: NodeId,
        /// Payload bytes.
        bytes: Bytes,
    },
    /// Publish peer health.
    Status {
        /// Peer identity.
        peer: NodeId,
        /// New health state.
        status: LinkStatus,
    },
    /// Finish an open request.
    Dial {
        /// Call identifier.
        call: CallId,
        /// Peer identity.
        peer: NodeId,
        /// Completion result.
        result: Result<(), LinkError>,
    },
}
