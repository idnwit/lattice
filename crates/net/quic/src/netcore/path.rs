//! One path to a peer and the pure path selector (13-path-control.md › Tick and liveness,
//! Selector; D58).

use std::net::SocketAddr;
use std::time::Duration;

/// Missed pings that kill a path (13-path-control.md, rule 10; proposed).
pub(crate) const MISSED_DEAD: u8 = 2;
/// Consecutive better rounds that switch (rule 22; proposed).
pub(crate) const BETTER_ROUNDS: u8 = 2;
/// Upgrade margin: at least this much better (rule 22; proposed).
const MARGIN_ABS: Duration = Duration::from_millis(10);
/// Upgrade margin: at least `rtt_cur / MARGIN_DIV` better (rule 22; proposed).
const MARGIN_DIV: u32 = 5;

/// One way to a peer: through the relay registration at `via`, or straight to `via`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Path {
    pub(crate) via: SocketAddr,
    /// Raw UDP to `via`, not through a relay.
    pub(crate) direct: bool,
    /// The last 3 RTT samples, newest first.
    rtts: [Option<Duration>; 3],
    /// A sample came since the last better round (rule 22).
    fresh: bool,
    pub(crate) missed: u8,
    pub(crate) better: u8,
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
            fresh: false,
            missed: 0,
            better: 0,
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
        self.fresh = true;
        self.missed = 0;
        self.sent = None;
    }

    /// The newest sample, if it came since the last better round.
    fn newest(&self) -> Option<Duration> {
        self.rtts.first().copied().flatten().filter(|_| self.fresh)
    }
}

/// The path to send on (rules 21–23). Pure: the same list, the same answer.
///
/// `current` dead: the alive path with the lowest RTT, else `current`. Otherwise the path
/// `better` for `BETTER_ROUNDS` rounds with the lowest RTT, else `current`. Ties go to list
/// order.
pub(crate) fn select(current: usize, paths: &[Path]) -> usize {
    let lowest = |pick: &dyn Fn(usize, &Path) -> bool| {
        let mut best: Option<(usize, Duration)> = None;
        for (i, p) in paths.iter().enumerate() {
            if let Some(rtt) = p.rtt().filter(|_| p.alive() && pick(i, p))
                && best.is_none_or(|(_, b)| rtt < b)
            {
                best = Some((i, rtt));
            }
        }
        best.map_or(current, |(i, _)| i)
    };
    if paths.get(current).is_none_or(Path::dead) {
        return lowest(&|_, _| true);
    }
    lowest(&|i, p| i != current && p.better >= BETTER_ROUNDS)
}

/// Rule 22, once per tick: each other alive path whose newest sample, fresh since the last
/// round, beats `current`'s RTT by the margin counts one more better round; any other path
/// starts again from 0. So one outlier counts for one round only.
pub(crate) fn count_better(current: usize, paths: &mut [Path]) {
    let cur = paths.get(current).filter(|p| p.alive()).and_then(Path::rtt);
    let bar = cur.map(|c| c.saturating_sub(MARGIN_ABS.max(c / MARGIN_DIV)));
    for (i, p) in paths.iter_mut().enumerate() {
        let faster = p.alive() && p.newest().zip(bar).is_some_and(|(r, b)| r < b);
        p.fresh = false;
        p.better = match (i != current) && faster {
            true => p.better.saturating_add(1),
            false => 0,
        };
    }
}
