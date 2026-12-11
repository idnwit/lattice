use crate::config::{PONG_TIMEOUT, RTT_SAMPLES};
use std::collections::BTreeMap;
use std::time::Duration;

/// Direct-chain liveness states of the spec table (CX-23).
///
/// The state is derived from time arithmetic instead of stored: a direct
/// chain is `Up` exactly when authenticated traffic was received on it within
/// `PONG_TIMEOUT`, `Punching` while a learned punching attempt is younger
/// than `PONG_TIMEOUT` without authenticated traffic yet, and `Down`
/// otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirectState {
    /// Initial state; no authenticated traffic within `PONG_TIMEOUT`.
    Down,
    /// Authenticated addr-exchange yielded the endpoint, no direct
    /// authenticated traffic yet, and the attempt is younger than
    /// `PONG_TIMEOUT`.
    Punching,
    /// Authenticated traffic received within `PONG_TIMEOUT`.
    Up,
}

/// Per-chain ping, RTT and liveness measurement state.
///
/// All times are monotonic caller-supplied `Duration`s, never wall clock.
#[derive(Debug, Default)]
pub(crate) struct ChainMeas {
    /// Smoothed-RTT sample window: the last `RTT_SAMPLES` round trips.
    pub(crate) samples: std::collections::VecDeque<Duration>,
    /// Unanswered pings: sequence number to monotonic send time.
    pub(crate) pending: BTreeMap<u64, Duration>,
    /// Next ping sequence number on this chain.
    pub(crate) next_seq: u64,
    /// Next monotonic time a ping is due on this chain.
    pub(crate) next_ping: Duration,
    /// Last time any authenticated control record arrived on this chain.
    pub(crate) last_auth: Option<Duration>,
    /// Consecutive pings that aged past `PONG_TIMEOUT` without a pong.
    pub(crate) missed: u32,
    /// Monotonic time punching through this learned endpoint started, if the
    /// chain entered `punching` from an authenticated addr-exchange.
    pub(crate) punching_since: Option<Duration>,
}

impl ChainMeas {
    /// Whether a direct chain with this measurement is up: any authenticated
    /// control traffic within `PONG_TIMEOUT` on its receive direction (CX-7,
    /// CX-23). Pongs additionally confirm round-trip time; pings, confirms and
    /// other records still prove receive-direction liveness. Without such
    /// traffic a chain is `punching` while its addr-exchange punching attempt
    /// is younger than `PONG_TIMEOUT` and `down` otherwise.
    pub(crate) fn direct_state(&self, now: Duration) -> DirectState {
        match self.last_auth {
            Some(last) if now.saturating_sub(last) < PONG_TIMEOUT => DirectState::Up,
            _ => match self.punching_since {
                Some(since) if now.saturating_sub(since) < PONG_TIMEOUT => DirectState::Punching,
                _ => DirectState::Down,
            },
        }
    }

    /// The monotonic time at which a punching attempt times out, if the chain
    /// is currently punching without authenticated traffic.
    pub(crate) fn punching_expiry(&self, now: Duration) -> Option<Duration> {
        let since = self.punching_since?;
        (now.saturating_sub(since) < PONG_TIMEOUT).then(|| since.saturating_add(PONG_TIMEOUT))
    }

    /// Smoothed RTT: the minimum of the last `RTT_SAMPLES` samples (CX-21).
    pub(crate) fn smoothed(&self) -> Option<Duration> {
        (!self.samples.is_empty()).then(|| self.samples.iter().copied().min().unwrap_or_default())
    }

    /// Records one authenticated round-trip sample on this chain.
    pub(crate) fn sample(&mut self, rtt: Duration) {
        self.samples.push_back(rtt);
        while self.samples.len() > RTT_SAMPLES {
            self.samples.pop_front();
        }
        self.missed = 0;
    }

    /// Expires unanswered pings older than `PONG_TIMEOUT`, counting them as
    /// missed. Returns the number of newly missed pings.
    pub(crate) fn expire(&mut self, now: Duration) -> u32 {
        let expired: Vec<u64> = self
            .pending
            .iter()
            .filter_map(|(seq, sent)| (now.saturating_sub(*sent) >= PONG_TIMEOUT).then_some(*seq))
            .collect();
        let count = expired.len() as u32;
        for seq in expired {
            self.pending.remove(&seq);
        }
        self.missed = self.missed.saturating_add(count);
        count
    }

    /// The oldest monotonic time at which a pending ping expires, if any.
    pub(crate) fn next_expiry(&self) -> Option<Duration> {
        self.pending
            .values()
            .copied()
            .min()
            .map(|sent| sent.saturating_add(PONG_TIMEOUT))
    }

    /// The monotonic time at which a direct chain with this measurement drops
    /// back down, if it is currently up.
    pub(crate) fn down_at(&self, now: Duration) -> Option<Duration> {
        let last = self.last_auth?;
        (now.saturating_sub(last) < PONG_TIMEOUT).then(|| last.saturating_add(PONG_TIMEOUT))
    }
}
