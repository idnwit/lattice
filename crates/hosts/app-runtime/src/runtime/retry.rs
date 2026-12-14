//! Per-concern retry deadlines for the worker runtime.

use std::time::{Duration, Instant};

use super::{MAX_RETRY_BACKOFF, MIN_RETRY_BACKOFF};

/// A deadline with exponential backoff, capped at [`MAX_RETRY_BACKOFF`].
pub(super) struct RetryState {
    pub(super) at: Option<Instant>,
    backoff: Duration,
}

impl RetryState {
    pub(super) const fn new() -> Self {
        Self {
            at: None,
            backoff: MIN_RETRY_BACKOFF,
        }
    }

    pub(super) fn blocked(&self, now: Instant) -> bool {
        self.at.is_some_and(|at| now < at)
    }

    pub(super) fn defer(&mut self, now: Instant) {
        self.at = Some(now + self.backoff);
        self.backoff = self.backoff.saturating_mul(2).min(MAX_RETRY_BACKOFF);
    }

    pub(super) fn clear(&mut self) {
        self.at = None;
        self.backoff = MIN_RETRY_BACKOFF;
    }

    pub(super) const fn next_at(&self) -> Option<Instant> {
        self.at
    }
}
