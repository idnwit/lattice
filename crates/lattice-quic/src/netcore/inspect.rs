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

    /// Oracle of 12-node.md, rule 10, recomputed from the tables: the peer's route when
    /// that registration holds a token, else the home relay's.
    pub(crate) fn route_of(&self, peer: NodeId) -> Option<SocketAddr> {
        let routed = self.peers.get(&peer).map(|p| p.via);
        let live = |a: SocketAddr| self.relays.get(a).filter(|r| r.client.is_registered());
        routed
            .and_then(live)
            .or_else(|| self.relays.home())
            .map(|r| r.addr)
    }

    /// Routes `peer` through `addr`, as a `RECV` from there would.
    pub(crate) fn set_route(&mut self, peer: NodeId, addr: SocketAddr) {
        if let Some(p) = self.peers.get_mut(&peer) {
            p.via = addr;
        }
    }
}
