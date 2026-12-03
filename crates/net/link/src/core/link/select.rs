//! The path selector (13-path-control.md, rules 21–23): a pure function over one peer's path
//! list, and the better-round count it reads. Relay and direct paths are entries of one
//! list, with no special case; the list holds the relay paths first, then each direct path
//! in the order it appeared.

use std::time::Duration;

/// Better rounds that switch (13-path-control.md, rule 22; proposed).
pub(super) const BETTER_ROUNDS: u8 = 2;
/// Upgrade margin, absolute (rule 22; proposed).
const MARGIN_ABS: Duration = Duration::from_millis(10);
/// Upgrade margin, relative: `rtt_cur / MARGIN_DIV` (rule 22; proposed).
const MARGIN_DIV: u32 = 5;

/// One path as the selector sees it (rules 9, 10, 22).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Seen {
    /// The minimum of its samples; `None` before the first one (rule 9).
    pub(super) rtt: Option<Duration>,
    /// `MISSED_DEAD` pings went unanswered (rule 10).
    pub(super) dead: bool,
    /// Its newest sample, when it came since the last tick (rule 22).
    pub(super) fresh: Option<Duration>,
    /// Consecutive better rounds (rule 22).
    pub(super) better: u8,
}

impl Seen {
    /// At least one sample and not dead (rule 10).
    pub(super) fn alive(&self) -> bool {
        self.rtt.is_some() && !self.dead
    }

    /// No sample yet and not dead (rule 10).
    fn is_new(&self) -> bool {
        self.rtt.is_none() && !self.dead
    }
}

/// The upgrade margin below `rtt_cur` (rule 22): `max(MARGIN_ABS, rtt_cur / MARGIN_DIV)`.
fn margin(rtt_cur: Duration) -> Duration {
    MARGIN_ABS.max(rtt_cur.checked_div(MARGIN_DIV).unwrap_or_default())
}

/// Rule 22, once per tick before [`select`]: while `current` is alive, each other alive path
/// whose fresh newest sample is below `rtt_cur` minus the margin gets one more better round;
/// any other path, one without a fresh sample included, goes back to 0.
pub(super) fn count_better(current: usize, paths: &mut [Seen]) {
    let rtt_cur = paths.get(current).filter(|c| c.alive()).and_then(|c| c.rtt);
    for (i, p) in paths.iter_mut().enumerate() {
        let below = match (rtt_cur, p.fresh) {
            (Some(cur), Some(sample)) if i != current && p.alive() => {
                cur.checked_sub(margin(cur)).is_some_and(|bar| sample < bar)
            }
            _ => false,
        };
        p.better = if below { p.better.saturating_add(1) } else { 0 };
    }
}

/// Rules 21–22: the index of the path to send on. A dead `current` gives the alive path with
/// the lowest RTT, else stays; a new `current` counts as alive. An alive one gives the path
/// with `better ≥ BETTER_ROUNDS` and the lowest RTT, else stays. Ties go to list order.
pub(super) fn select(current: usize, paths: &[Seen]) -> usize {
    let kept = paths.get(current).is_some_and(|c| c.alive() || c.is_new());
    let lowest = |ok: fn(&Seen) -> bool| {
        paths
            .iter()
            .enumerate()
            .filter(|(_, p)| ok(p))
            .min_by_key(|(i, p)| (p.rtt, *i))
            .map(|(i, _)| i)
    };
    if kept {
        lowest(|p| p.alive() && p.better >= BETTER_ROUNDS).unwrap_or(current)
    } else {
        lowest(Seen::alive).unwrap_or(current)
    }
}

#[cfg(test)]
mod tests;
