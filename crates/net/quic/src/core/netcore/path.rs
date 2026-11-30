//! One path to a peer: its liveness and RTT from the peer ping (13-path-control.md › Tick
//! and liveness; D58). The selector over several paths lands with M2.5.

use std::net::SocketAddr;
use std::time::Duration;

/// Missed pings that kill a path (13-path-control.md, rule 10; proposed).
pub(crate) const MISSED_DEAD: u8 = 2;

/// One way to a peer: through the relay registration at `via`, or straight to `via`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Path {
    pub(crate) via: SocketAddr,
    /// Raw UDP to `via`, not through a relay.
    pub(crate) direct: bool,
    /// The last 3 RTT samples, newest first.
    rtts: [Option<Duration>; 3],
    pub(crate) missed: u8,
    /// The `t` of the last `PEER_PING` no `PEER_PONG` answered yet (rule 5).
    pub(crate) sent: Option<u64>,
}

impl Path {
    /// A new path: no sample, no miss (rule 10).
    pub(crate) fn new(via: SocketAddr, direct: bool) -> Self {
        Self {
            via,
            direct,
            rtts: [None; 3],
            missed: 0,
            sent: None,
        }
    }

    /// The minimum of the samples; no smoothing (rule 9).
    pub(crate) fn rtt(&self) -> Option<Duration> {
        self.rtts.iter().flatten().min().copied()
    }

    /// At least 1 sample and fewer than `MISSED_DEAD` misses (rule 10).
    pub(crate) fn alive(&self) -> bool {
        self.rtt().is_some() && !self.dead()
    }

    pub(crate) fn dead(&self) -> bool {
        self.missed >= MISSED_DEAD
    }

    /// A `PEER_PONG` answered the last `PEER_PING` after `rtt` (rule 8).
    pub(crate) fn answered(&mut self, rtt: Duration) {
        self.rtts.rotate_right(1);
        if let Some(newest) = self.rtts.first_mut() {
            *newest = Some(rtt);
        }
        self.missed = 0;
        self.sent = None;
    }
}
