use lattice_link_contract::{PathKind, PeerState};
use std::time::Duration;

/// Latest read-only connectivity view of one pinned peer.
///
/// Each field is absent exactly when connectivity exposes no runtime value
/// for that peer (CX-48). The runtime never mutates connectivity through this
/// snapshot type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerStatus {
    /// Peer connection state, when connectivity has runtime state.
    pub state: Option<PeerState>,
    /// Selected path kind, when connectivity has selected a path.
    pub path: Option<PathKind>,
    /// Smoothed RTT of the selected path, once measured (CX-68).
    pub rtt: Option<Duration>,
}

/// Immutable snapshot map of pinned peers, startup-installed or live-installed,
/// to their latest connectivity status.
pub type StatusMap = std::collections::BTreeMap<lattice_link_contract::NodeId, PeerStatus>;
