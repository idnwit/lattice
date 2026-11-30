//! Test-only views of `NetCore`'s state, for the `Node` harness tests.

use super::NetCore;
use lattice_key::NodeId;
use std::net::SocketAddr;

/// State for `Node` harness tests (12-node.md › Invariants).
impl NetCore {
    /// The peer's health; `None` while untracked.
    pub(crate) fn peer_healthy(&self, peer: NodeId) -> Option<bool> {
        self.peers.get(&peer).map(|p| p.healthy())
    }

    /// Routes `peer` through `addr`, as a `RECV` from there would.
    pub(crate) fn set_route(&mut self, peer: NodeId, addr: SocketAddr) {
        if let Some(p) = self.peers.get_mut(&peer) {
            p.reroute(addr);
        }
    }
}
