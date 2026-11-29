//! Test-only views of `NetCore`'s state, for the `Node` harness tests.

use super::NetCore;
use lattice_key::NodeId;
use std::net::SocketAddr;

/// State for `Node` harness tests (12-node.md › Invariants).
impl NetCore {
    /// Whether the registration at `addr` is in an open round.
    pub(crate) fn in_round(&self, addr: SocketAddr) -> bool {
        self.relays.get(addr).is_some_and(|r| r.round.is_some())
    }

    /// The peer's health and whether it has unanswered sends.
    pub(crate) fn peer_state(&self, peer: NodeId) -> Option<(bool, bool)> {
        let p = self.peers.get(&peer)?;
        Some((p.healthy, p.unanswered_since.is_some()))
    }

    /// Routes `peer` through `addr`, as a `RECV` from there would.
    pub(crate) fn set_route(&mut self, peer: NodeId, addr: SocketAddr) {
        if let Some(p) = self.peers.get_mut(&peer) {
            p.via = addr;
        }
    }
}
