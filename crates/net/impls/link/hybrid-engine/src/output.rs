use bytes::Bytes;
use lattice_link_contract::{NodeId, PeerName, PeerState, Transmit};

/// Outputs from the sans-IO hybrid engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HybridOutput {
    /// Send raw bytes to an endpoint.
    Transmit(Transmit),
    /// Deliver a peer-attributed datagram upward. Connectivity authenticates
    /// the control session and route gate; payload plaintext itself remains
    /// opaque and must be authenticated by the upper layer when it needs that.
    Datagram {
        /// Peer identity.
        peer: NodeId,
        /// Payload bytes.
        bytes: Bytes,
    },
    /// A peer proved the open invite and holds it (PAIR-66).
    Paired {
        /// Peer identity.
        peer: NodeId,
        /// The name the peer sent.
        name: PeerName,
    },
    /// A peer answered a handshake that carried the pairing proof.
    Proved {
        /// Peer identity.
        peer: NodeId,
    },
    /// Publish peer connection state.
    Status {
        /// Peer identity.
        peer: NodeId,
        /// New connection state.
        state: PeerState,
    },
}
