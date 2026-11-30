//! Config calls of `NetCore`: not events, they keep their meaning (10-netcore.md › Actions
//! out): the home relay, dial registrations, routes, sends, statuses.

use super::relays::Ready;
use super::stall::Peer;
use super::{MAX_PEERS, NetCore, same_endpoint};
use lattice_key::NodeId;
use lattice_transport::{HomeRelay, RelayError, RelayStatus, TransportError};
use std::net::SocketAddr;
use std::time::Duration;

impl NetCore {
    /// Moves the home registration (specs/10-settings.md, rule 35); false when unchanged.
    pub(crate) fn set_home(&mut self, relay: HomeRelay) -> bool {
        let changed = self.relays.set_home(relay);
        self.refresh();
        changed
    }

    /// Takes one use of the registration at a dial target's relay (Connect sequence
    /// step 3).
    pub(crate) fn acquire(&mut self, addr: SocketAddr, relay_id: NodeId) -> Result<(), RelayError> {
        let got = self.relays.acquire(addr, relay_id);
        self.refresh();
        got
    }

    /// Gives back one use; an extra registration with none left ends, with the routes
    /// through it (step 7).
    pub(crate) fn release(&mut self, addr: SocketAddr) {
        if self.relays.release(addr) {
            self.peers.retain(|_, p| !same_endpoint(p.via, addr));
        }
        self.refresh();
    }

    /// The peer's health now; an untracked peer is healthy (12-node.md, rule 12).
    pub(crate) fn healthy(&self, peer: NodeId) -> bool {
        self.peers.get(&peer).is_none_or(|p| p.healthy)
    }

    /// Whether `peer` is tracked: routed by a dial or a connection.
    pub(crate) fn tracks(&self, peer: NodeId) -> bool {
        self.peers.contains_key(&peer)
    }

    /// Routes `peer` through the relay at `addr`: a dial through it, or an inbound
    /// connection that came through it. Only these create a peer.
    pub(crate) fn route(&mut self, now: Duration, peer: NodeId, addr: SocketAddr) {
        if self.peers.len() < MAX_PEERS || self.peers.contains_key(&peer) {
            let p = self
                .peers
                .entry(peer)
                .or_insert_with(|| Peer::new(addr, now));
            p.via = addr;
        }
        self.refresh();
    }

    /// Forgets `peer`: no connection to it is left.
    pub(crate) fn forget(&mut self, peer: NodeId) {
        self.peers.remove(&peer);
        self.refresh();
    }

    /// Whether `peer` has unanswered sends: an ack-eliciting send to it needs no `Tick`
    /// at once (12-node.md, rule 11).
    pub(crate) fn needs_tick(&self, peer: NodeId) -> bool {
        self.peers
            .get(&peer)
            .is_some_and(|p| p.unanswered_since.is_none())
    }

    /// Wraps `packet` for `peer` in a `SEND` through its route, else through the home
    /// relay. Returns where to send it; `None` while neither is registered (12-node.md,
    /// rule 10).
    pub(crate) fn wrap_send(
        &self,
        peer: NodeId,
        packet: &[u8],
        out: &mut Vec<u8>,
    ) -> Option<SocketAddr> {
        let routed = self
            .peers
            .get(&peer)
            .and_then(|p| self.relays.get(p.via))
            .filter(|r| r.client.is_registered());
        let reg = routed.or_else(|| self.relays.home())?;
        reg.client.wrap_send(peer, packet, out)?;
        Some(reg.addr)
    }

    /// Whether a dial may use the registration at `addr` now.
    pub(crate) fn ready(&self, addr: SocketAddr) -> Ready {
        self.relays.ready(addr)
    }

    /// The error of a registration wait at `addr` that ran out (rule 23).
    pub(crate) fn timed_out(&self, addr: SocketAddr) -> TransportError {
        self.relays.timed_out(addr)
    }

    /// The home relay's address; `None` in direct-only mode.
    pub(crate) fn home_addr(&self) -> Option<SocketAddr> {
        self.relays.home().map(|r| r.addr)
    }

    /// A fresh nonce from the core's source: for the dial rule's relay probes.
    pub(crate) fn nonce(&mut self) -> Option<[u8; 16]> {
        self.nonces.next()
    }

    /// Every registration's status, the home relay first.
    pub(crate) fn statuses(&self) -> Vec<RelayStatus> {
        self.relays.statuses()
    }
}
