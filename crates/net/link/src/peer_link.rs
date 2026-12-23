use crate::pairing::{PairingProof, PairingSecret, PeerName};
use crate::types::{NodeId, PeerState};
use crate::{Chain, PathKind};
use bytes::Bytes;
use std::net::SocketAddr;
use std::time::Duration;

/// Maximum connectivity payload bytes accepted by `send` (code const, CX-49).
///
/// A payload larger than this is silently dropped. The value is the
/// conservative v1 default so datagrams fit the IPv6 minimum MTU after
/// link, control-session and upper-layer framing overhead.
pub const MAX_DATAGRAM: usize = 1200;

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
    /// Opens, replaces (`Some`) or ends (`None`) the one invite (PAIR-62).
    ///
    /// While it is open, an unpinned peer whose handshake carries the secret
    /// is pinned and reported as [`LinkOutput::Paired`] (PAIR-65, PAIR-66).
    /// Ending it unpins that peer unless [`PeerLink::pin`] was called for it
    /// since.
    Invite(Option<PairingSecret>),
    /// Sets or clears what every handshake to `peer` proves with. While it
    /// is set and unanswered, a live session does not stop a new handshake,
    /// and the first answer is reported as [`LinkOutput::Proved`].
    PairWith {
        /// The peer to prove to.
        peer: NodeId,
        /// The secret and the local name; `None` clears them.
        proof: Option<PairingProof>,
    },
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
    /// Peer connection state changed.
    Status {
        /// Peer identity.
        peer: NodeId,
        /// New connection state.
        state: PeerState,
    },
    /// An unpinned or pinned peer proved the open invite and holds it.
    Paired {
        /// Peer identity.
        peer: NodeId,
        /// The name the peer sent.
        name: PeerName,
    },
    /// A peer answered a handshake that carried a secret.
    Proved {
        /// Peer identity.
        peer: NodeId,
    },
    /// Local link processing failed outside one operation call.
    Error {
        /// Failure class.
        error: LinkError,
    },
}

/// Peer-link errors.
///
/// Only operations that can fail expose these: `pin` and `add_chains`.
/// `send` is fire-and-forget and never fails (CX-26, CX-49).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    /// The peer identity is not a valid connectivity identity (CX-44): its
    /// ed25519 public key is not a canonical encoding, is small-order, or is
    /// outside the main subgroup.
    #[error("invalid peer identity")]
    InvalidPeer,
    /// Underlying datagram I/O failed.
    #[error("link io failed")]
    Io,
}

impl LinkError {
    /// Stable machine-readable error code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidPeer => "link.invalid_peer",
            Self::Io => "link.io",
        }
    }
}

/// Authenticated peer-keyed datagram service used by reliable transports.
///
/// Initiation is implicit: installing a pin or a chain for a peer starts
/// control-session initiation; there is no open call. All operations key
/// peers by `NodeId` only — never by IP, port, or relay route (I-1).
pub trait PeerLink: Send {
    /// Local node identity.
    fn local_id(&self) -> NodeId;

    /// Installs the peer trust pin used by control-session admission.
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidPeer`] when `peer` is not a valid connectivity
    /// identity (CX-44).
    fn pin(&mut self, now: Duration, peer: NodeId) -> Result<(), LinkError>;

    /// Removes the peer trust pin.
    fn unpin(&mut self, now: Duration, peer: NodeId);

    /// Whether `peer` currently holds an installed trust pin.
    fn is_pinned(&self, peer: NodeId) -> bool;

    /// Installs or replaces the peer's externally supplied chain set.
    ///
    /// Implementations deduplicate with [`crate::dedupe_chains`] (CX-29).
    /// Runtime-learned addr-exchange chains are connectivity-internal state
    /// layered over this set, never input to it (CX-47).
    ///
    /// # Errors
    ///
    /// [`LinkError::InvalidPeer`] when `peer` is not a valid connectivity
    /// identity (CX-44).
    fn add_chains(
        &mut self,
        now: Duration,
        peer: NodeId,
        chains: &[Chain],
    ) -> Result<(), LinkError>;

    /// Drops the peer's chains and runtime state without removing its pin.
    fn remove_peer(&mut self, now: Duration, peer: NodeId);

    /// Sends one raw upper-layer datagram to a peer, fire-and-forget.
    ///
    /// UDP semantics (CX-26): datagrams to an unknown, unpinned or chainless
    /// peer are dropped silently, as is a payload larger than
    /// [`MAX_DATAGRAM`] (CX-49). The state machine is how upper layers learn
    /// reachability.
    fn send(&mut self, now: Duration, peer: NodeId, bytes: &[u8]);

    /// Whether the peer's selected chain traverses a relay.
    ///
    /// Returns no value for a peer with no installed runtime state (CX-48).
    fn path(&self, peer: NodeId) -> Option<PathKind>;

    /// The peer's connection state.
    ///
    /// Returns no value for a peer with no installed runtime state (CX-48).
    fn state(&self, peer: NodeId) -> Option<PeerState>;

    /// Smoothed RTT of the peer's selected chain (CX-21).
    ///
    /// Returns no value while no chain is selected or the selected chain
    /// has no RTT sample (CX-68).
    fn rtt(&self, peer: NodeId) -> Option<Duration>;

    /// Delivers one owner input.
    fn handle(&mut self, now: Duration, input: LinkInput);

    /// Takes the next peer-link output.
    fn poll_output(&mut self) -> Option<LinkOutput>;

    /// Next monotonic deadline the owner should wait for.
    fn deadline(&self) -> Option<Duration>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_error_codes_are_stable() {
        let cases: &[(LinkError, &str)] = &[
            (LinkError::InvalidPeer, "link.invalid_peer"),
            (LinkError::Io, "link.io"),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), *code, "case={code}");
        }
    }

    #[test]
    fn max_datagram_is_a_positive_code_const() {
        const {
            assert!(MAX_DATAGRAM >= 1200);
        }
    }
}
