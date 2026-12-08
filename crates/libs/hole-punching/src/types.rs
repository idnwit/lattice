use std::net::SocketAddr;
use std::time::Duration;

/// One candidate path state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateState {
    /// The candidate was learned but not probed yet.
    New,
    /// A probe is waiting for its exact reply token.
    Probing,
    /// A matching reply validated the candidate.
    Up,
    /// The candidate is considered down.
    Down,
}

/// Inputs for the sans-IO punching engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PunchInput {
    /// Replace the authenticated candidate set for this peer.
    SetCandidates {
        /// Authenticated candidate endpoints.
        candidates: Vec<SocketAddr>,
        /// Current monotonic time.
        now: Duration,
    },
    /// A raw datagram arrived from an endpoint.
    Datagram {
        /// Source endpoint.
        src: SocketAddr,
        /// Raw datagram bytes.
        bytes: Vec<u8>,
        /// Current monotonic time.
        now: Duration,
    },
    /// Monotonic time advanced.
    Tick {
        /// Current monotonic time.
        now: Duration,
    },
    /// Local network interfaces changed.
    NetworkChanged,
}

/// Outputs from the sans-IO punching engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PunchOutput {
    /// Send raw bytes to an endpoint.
    Send {
        /// Destination endpoint.
        dst: SocketAddr,
        /// Probe bytes.
        bytes: Vec<u8>,
    },
    /// The datagram is not a probe and belongs to another protocol layer.
    Forward {
        /// Source endpoint.
        src: SocketAddr,
        /// Original datagram bytes.
        bytes: Vec<u8>,
    },
    /// A candidate was validated and has an RTT estimate.
    CandidateUp {
        /// Validated endpoint.
        candidate: SocketAddr,
        /// Measured round-trip time.
        rtt: Duration,
    },
    /// A candidate is no longer usable.
    CandidateDown {
        /// Failed endpoint.
        candidate: SocketAddr,
    },
}
