//! What the client makes of a relay datagram.

use crate::codec::ObservedAddr;
use lattice_key::NodeId;
use std::ops::Range;

/// What a relay datagram meant for this node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientEvent {
    /// `REG_OK`: registered; the relay sees us at `observed`.
    Registered {
        /// Our public address as the relay saw it.
        observed: ObservedAddr,
    },
    /// `PONG` showed a new observed address (NAT rebinding). The registration is suspect:
    /// a `REGISTER` is due now, unless it retries already; the token stays until its
    /// `REG_OK` (rule 16).
    AddrChanged {
        /// New public address.
        observed: ObservedAddr,
    },
    /// `PONG` with the observed address unchanged, while registered (10-netcore.md,
    /// rule 6).
    Pong,
    /// `RECV`: a QUIC packet from `src`, at `packet` within the datagram.
    Packet {
        /// Sending node.
        src: NodeId,
        /// Byte range of the QUIC packet in the input datagram.
        packet: Range<usize>,
    },
    /// `COOKIE`: a `REGISTER` with the new cookie is due now (rule 22).
    RegisterDue,
}
