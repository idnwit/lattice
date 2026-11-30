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

    /// The peer's health; `None` while untracked.
    pub(crate) fn peer_healthy(&self, peer: NodeId) -> Option<bool> {
        self.peers.get(&peer).map(|p| p.healthy())
    }

    /// Adds a second relay path to `peer` through `via`, as M2.5 will add a direct one.
    pub(crate) fn add_path(&mut self, peer: NodeId, via: SocketAddr) {
        if let Some(p) = self.peers.get_mut(&peer) {
            p.paths.push(super::path::Path::new(via, false));
        }
    }

    /// Routes `peer` through `addr`, as a `RECV` from there would.
    pub(crate) fn set_route(&mut self, peer: NodeId, addr: SocketAddr) {
        if let Some(p) = self.peers.get_mut(&peer) {
            p.reroute(addr);
        }
    }
}
