//! Bounded-backoff state machine for reconnecting to `latticed-proc` after
//! an unexpected IPC connection drop while running (LD-29, IDR-27).

use std::time::{Duration, Instant};

/// Initial delay before attempting to reconnect to `latticed-proc` (LD-29).
pub(super) const PROC_RECONNECT_INITIAL_BACKOFF: Duration = Duration::from_millis(50);

/// Maximum doubling delay between `latticed-proc` reconnect attempts (LD-29).
pub(super) const PROC_RECONNECT_MAX_BACKOFF: Duration = Duration::from_secs(1);

/// Maximum reconnect attempts before declaring `latticed-proc` loss
/// unrecoverable (LD-29, IDR-27).
pub(super) const PROC_RECONNECT_MAX_ATTEMPTS: u32 = 5;

/// Outcome of recording a failed `latticed-proc` reconnect attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReconnectFailure {
    /// Another bounded-backoff attempt is scheduled.
    RetryScheduled,
    /// Reconnect budget exhausted; daemon loss is unrecoverable (IDR-27).
    Exhausted,
}

/// Reconnect lifecycle state for the `latticed-proc` IPC connection (LD-29).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProcReconnect {
    /// Connected to `latticed-proc`, or never attached.
    Idle,
    /// Reconnect in progress with bounded exponential backoff.
    Pending {
        attempts_done: u32,
        next_at: Instant,
        backoff: Duration,
    },
    /// Bounded retries exhausted; process-using instances were marked `failed`.
    Lost,
}

impl ProcReconnect {
    pub(super) const fn new() -> Self {
        Self::Idle
    }

    pub(super) fn begin(&mut self, now: Instant) -> bool {
        if !matches!(self, Self::Idle) {
            return false;
        }
        *self = Self::Pending {
            attempts_done: 0,
            next_at: now + PROC_RECONNECT_INITIAL_BACKOFF,
            backoff: PROC_RECONNECT_INITIAL_BACKOFF,
        };
        true
    }

    pub(super) const fn is_pending(self) -> bool {
        matches!(self, Self::Pending { .. })
    }

    pub(super) const fn next_at(self) -> Option<Instant> {
        match self {
            Self::Pending { next_at, .. } => Some(next_at),
            Self::Idle | Self::Lost => None,
        }
    }

    pub(super) fn due(self, now: Instant) -> bool {
        matches!(self, Self::Pending { next_at, .. } if now >= next_at)
    }

    pub(super) fn record_failure(&mut self, now: Instant) -> ReconnectFailure {
        let Self::Pending {
            attempts_done,
            backoff,
            ..
        } = *self
        else {
            return ReconnectFailure::Exhausted;
        };
        let next_attempts = attempts_done.saturating_add(1);
        if next_attempts >= PROC_RECONNECT_MAX_ATTEMPTS {
            *self = Self::Lost;
            return ReconnectFailure::Exhausted;
        }
        let next_backoff = backoff.saturating_mul(2).min(PROC_RECONNECT_MAX_BACKOFF);
        *self = Self::Pending {
            attempts_done: next_attempts,
            next_at: now + next_backoff,
            backoff: next_backoff,
        };
        ReconnectFailure::RetryScheduled
    }

    pub(super) fn succeed(&mut self) {
        *self = Self::Idle;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{
        PROC_RECONNECT_INITIAL_BACKOFF, PROC_RECONNECT_MAX_ATTEMPTS, PROC_RECONNECT_MAX_BACKOFF,
        ProcReconnect, ReconnectFailure,
    };

    #[test]
    fn reconnect_doubles_backoff_and_exhausts_at_max_attempts() {
        let mut state = ProcReconnect::new();
        let mut now = Instant::now();
        assert!(state.begin(now), "case=begin");
        assert!(state.is_pending());

        let mut expected_delay = PROC_RECONNECT_INITIAL_BACKOFF;
        for attempt in 1..PROC_RECONNECT_MAX_ATTEMPTS {
            let next_at = state.next_at().expect("scheduled deadline");
            assert_eq!(
                next_at,
                now + expected_delay,
                "case=delay-attempt-{attempt}"
            );
            assert!(!state.due(next_at - Duration::from_nanos(1)));
            assert!(state.due(next_at));
            now = next_at;
            assert_eq!(
                state.record_failure(now),
                ReconnectFailure::RetryScheduled,
                "case=retry-{attempt}"
            );
            expected_delay = expected_delay
                .saturating_mul(2)
                .min(PROC_RECONNECT_MAX_BACKOFF);
        }

        let final_at = state.next_at().expect("final deadline");
        assert_eq!(final_at, now + expected_delay, "case=final-delay");
        assert_eq!(
            state.record_failure(final_at),
            ReconnectFailure::Exhausted,
            "case=exhausted"
        );
        assert_eq!(state, ProcReconnect::Lost);
        assert_eq!(state.next_at(), None);
        assert!(!state.begin(final_at), "case=stays-lost");
    }

    #[test]
    fn reconnect_success_resets_state_for_future_disconnect() {
        let mut state = ProcReconnect::new();
        let now = Instant::now();
        assert!(state.begin(now));
        let first = state.next_at().expect("first");
        assert_eq!(
            state.record_failure(first),
            ReconnectFailure::RetryScheduled
        );
        state.succeed();
        assert_eq!(state, ProcReconnect::Idle);
        let later = first + Duration::from_secs(1);
        assert!(state.begin(later));
        assert_eq!(
            state.next_at(),
            Some(later + PROC_RECONNECT_INITIAL_BACKOFF),
            "case=reset-to-initial"
        );
    }
}
