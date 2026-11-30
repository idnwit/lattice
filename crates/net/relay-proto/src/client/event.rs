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
    /// `PONG` showed a new observed address (NAT rebinding). A `REGISTER` is due
    /// now; the token stays until its `REG_OK` (rule 16).
    AddrChanged {
        /// New public address.
        observed: ObservedAddr,
    },
    /// `PONG` with the observed address unchanged, while registered: the relay path
    /// works (10-netcore.md, rule 6).
    Pong,
    /// `RECV`: a QUIC packet from `src`, at `packet` within the datagram.
    Packet {
        /// Sending node.
        src: NodeId,
        /// Byte range of the QUIC packet in the input datagram.
        packet: Range<usize>,
    },
    /// `COOKIE`: a `REGISTER` with the new cookie is due now (rule 22). Also after a
    /// mismatched relay id below [`ID_MISMATCH_LIMIT`](super::ID_MISMATCH_LIMIT) (rule 28).
    RegisterDue,
    /// `COOKIE` gave the relay id to a client without one: it is pinned now, and a
    /// `REGISTER` signed over it is due now (rules 25–26). The driver persists the pin.
    IdLearned {
        /// The relay's key.
        relay_id: NodeId,
    },
    /// Registration stopped for good on a relay id error (rules 26 and 28). Only a new
    /// client (a re-pin, or another relay) registers again.
    Stopped(IdError),
    /// `PUNCH_GO`: start probing `peer`.
    PunchGo {
        /// Peer to probe.
        peer: NodeId,
        /// Shared probe nonce.
        punch_nonce: [u8; 16],
    },
}

/// Why a client stopped registering (01-transport.md, Relay rules 26 and 28).
///
/// The driver maps it to a code: [`IdError::Mismatched`] is `relay.id_changed` for the
/// home relay's pin and `relay.id_mismatch` for a peer's address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdError {
    /// [`ID_MISMATCH_LIMIT`](super::ID_MISMATCH_LIMIT) attempts in a row brought only another relay id.
    Mismatched,
    /// No expected id, and the relay's `COOKIE` carries none (`relay.no_id`).
    Missing,
}
