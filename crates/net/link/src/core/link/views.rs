//! Test views of `LinkCore`'s state and a record hook, for the invariants.

use super::*;
use lattice_relay_proto::LinkRecord;

impl LinkCore {
    /// Test view: the expensive steps so far.
    pub(crate) fn work(&self) -> Work {
        self.work
    }

    /// Test hook: a `PING` record to `peer` on its send session, as D64 step 6 will send.
    pub(crate) fn send_record(&mut self, now: Duration, peer: PeerAddr) -> Option<Transmit> {
        let node = self.peers.node_at(peer)?;
        let index = self.send_index(now, &node)?;
        let Some(Slot::Session(s)) = self.slots.get_mut(&index) else {
            return None;
        };
        let path = s.path();
        let bytes = s.seal(&LinkRecord::Ping(0))?;
        self.wrap(path, node, bytes)
    }

    /// Test view: trusted-share `INIT`s in the current window.
    pub(crate) fn trusted_taken(&self) -> u32 {
        self.budget.trusted_taken()
    }

    /// Test view: how many link peers exist.
    pub(crate) fn peer_count(&self) -> usize {
        self.peers.iter().count()
    }

    /// Test view: half-open and confirmed sessions, and unanswered `INIT`s.
    pub(crate) fn slot_count(&self) -> usize {
        self.slots.len()
    }

    /// Test view: our and the peer's index of the session we send on to `node`.
    pub(crate) fn send_pair(
        &self,
        now: Duration,
        node: &NodeId,
    ) -> Option<(SessionIndex, SessionIndex)> {
        let index = self.send_index(now, node)?;
        let s = self.sending(&index)?;
        Some((index, s.remote()))
    }
}
