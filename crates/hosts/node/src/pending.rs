//! The pending-pin state machine: time goes in, expired peers come out. A
//! pending pin lives in memory only. It reads no clock and does no I/O.

use lattice_link_contract::NodeId;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long a deck tries to reach a worker (`PAIR_CONNECT_TTL`, PAIR-68).
pub(crate) const PAIR_CONNECT_TTL: Duration = Duration::from_secs(60);

/// How long a worker waits with an open invite (`PAIR_INVITE_TTL`, PAIR-63).
pub(crate) const PAIR_INVITE_TTL: Duration = Duration::from_secs(300);

/// The deadlines of the pending pins. A peer not in here never expires.
#[derive(Debug)]
pub(crate) struct PendingPins {
    ttl: Duration,
    deadlines: BTreeMap<NodeId, Instant>,
}

impl PendingPins {
    pub(crate) const fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            deadlines: BTreeMap::new(),
        }
    }

    /// Starts, or restarts, the time of `peer` (PAIR-68); returns its
    /// deadline.
    pub(crate) fn start(&mut self, now: Instant, peer: NodeId) -> Instant {
        let deadline = now + self.ttl;
        self.deadlines.insert(peer, deadline);
        deadline
    }

    /// Stops the time of `peer`, returning the deadline it had.
    pub(crate) fn settle(&mut self, peer: NodeId) -> Option<Instant> {
        self.deadlines.remove(&peer)
    }

    /// Takes every peer whose time passed at `now` (PAIR-68).
    pub(crate) fn expire(&mut self, now: Instant) -> Vec<NodeId> {
        let expired: Vec<NodeId> = self
            .deadlines
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(peer, _)| *peer)
            .collect();
        for peer in &expired {
            self.deadlines.remove(peer);
        }
        expired
    }

    /// When the next pin expires.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.deadlines.values().copied().min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const TTL: Duration = Duration::from_secs(60);

    fn peer(seed: u8) -> NodeId {
        NodeId::from_bytes([seed; 32])
    }

    #[test]
    fn a_pin_expires_exactly_after_the_ttl() {
        let start = Instant::now();
        let mut pins = PendingPins::new(TTL);
        pins.start(start, peer(1));
        assert_eq!(pins.next_deadline(), Some(start + TTL), "case=deadline");
        let before = start + TTL - Duration::from_millis(1);
        assert!(pins.expire(before).is_empty(), "case=early");
        assert_eq!(pins.expire(start + TTL), [peer(1)], "case=due");
        assert_eq!(pins.next_deadline(), None, "case=empty");
    }

    #[test]
    fn adding_again_restarts_and_settling_stops_the_time() {
        let start = Instant::now();
        let later = start + Duration::from_secs(30);
        let mut pins = PendingPins::new(TTL);
        pins.start(start, peer(1));
        pins.start(start, peer(2));
        pins.start(later, peer(1));
        assert!(pins.settle(peer(2)).is_some(), "case=settled");
        assert!(pins.settle(peer(2)).is_none(), "case=twice");
        assert!(pins.expire(start + TTL).is_empty(), "case=restarted");
        assert_eq!(pins.expire(later + TTL), [peer(1)], "case=restarted_due");
    }

    proptest! {
        // Oracle: a plain list of the last start of each still-pending peer.
        #[test]
        fn only_a_peer_pending_for_the_whole_ttl_expires(
            steps in proptest::collection::vec((0_u8..4, 0_u8..3, 0_u64..50), 0..60)
        ) {
            let start = Instant::now();
            let mut now = start;
            let mut pins = PendingPins::new(TTL);
            let mut model: BTreeMap<u8, Instant> = BTreeMap::new();
            for (who, action, seconds) in steps {
                now += Duration::from_secs(seconds);
                match action {
                    0 => { pins.start(now, peer(who)); model.insert(who, now); }
                    1 => { pins.settle(peer(who)); model.remove(&who); }
                    _ => {
                        let want: Vec<NodeId> = model
                            .iter()
                            .filter(|(_, since)| now.duration_since(**since) >= TTL)
                            .map(|(who, _)| peer(*who))
                            .collect();
                        prop_assert_eq!(pins.expire(now), want);
                        model.retain(|_, since| now.duration_since(*since) < TTL);
                    }
                }
                prop_assert_eq!(pins.next_deadline(), model.values().min().map(|since| *since + TTL));
            }
        }
    }
}
