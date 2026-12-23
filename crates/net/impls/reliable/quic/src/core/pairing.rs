//! Pairing as the transport sees it: what the peer link reports, and the new
//! connection that follows an answered proof.

use super::QuicCore;
use crate::PairingEvent;
use lattice_link_contract::{NodeId, PeerLink};
use lattice_reliable_contract::CloseReason;
use std::time::Duration;

/// Events held for the owner; pairing is user-rate, so this never fills.
const MAX_PAIRING_EVENTS: usize = 16;

impl<L: PeerLink> QuicCore<L> {
    pub(super) fn push_pairing(&mut self, event: PairingEvent) {
        if self.pairing.len() < MAX_PAIRING_EVENTS {
            self.pairing.push_back(event);
        }
    }

    pub(crate) fn poll_pairing(&mut self) -> Option<PairingEvent> {
        self.pairing.pop_front()
    }

    /// The peer answered a pairing proof. Connections from before prove
    /// nothing about this pairing, and may be dead on a peer that restarted,
    /// so they close and a new one is dialed; its establishment is reported
    /// as [`PairingEvent::Connected`]. A dial in flight is kept: it is new.
    pub(super) fn reconnect_proved(&mut self, now: Duration, peer: NodeId) {
        if self.shutdown {
            return;
        }
        let at = self.at(now);
        let mut dialing = false;
        for state in self.conns.values_mut() {
            if state.attributed != peer || state.lost.is_some() {
                continue;
            }
            if state.ready {
                Self::close_conn(state, at, CloseReason::Done);
            } else {
                dialing |= state.dialed;
            }
        }
        let conns = &self.conns;
        self.accepted
            .retain(|key| conns.get(key).is_some_and(|state| state.lost.is_none()));
        self.wanted.insert(peer);
        self.redial.remove(&peer);
        self.awaiting.insert(peer);
        // A dial that cannot start is retried like any other (RL-15).
        if !dialing && self.start_connect(peer, now).is_err() {
            self.redial.insert(peer, now);
        }
    }
}
