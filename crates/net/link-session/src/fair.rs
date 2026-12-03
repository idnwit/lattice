//! The proven share as a fair queue across sources (16-link-handshake.md, rules 14, 16, 17).
//!
//! A per-`INIT` yes or no cannot keep rule 17 once attackers change their source count: the
//! first sources of a window would each be owed a share the later ones need. So proven
//! `INIT`s wait in one round-robin queue, one per source, and leave it on a fixed pace of
//! [`PROVEN_SHARE`] slots a window. A backlogged source waits at most one round of the
//! sources queued with it, so with `k` other sources in a window it gets at least
//! `PROVEN_SHARE / (k + 1)` slots of it, and at most [`SOURCE_INITS`] (rule 16).

use crate::budget::{PROVEN_SHARE, SOURCE_INITS, WINDOW};
use crate::origin::Source;
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

/// Queued sources at most: one per slot of a window; more could never all be served in one.
const MAX_QUEUED: usize = 64;
/// The pace: one slot every `WINDOW / PROVEN_SHARE` (15.625 ms).
const SLOT: Duration = Duration::from_nanos(15_625_000);
const _: () = assert!(SLOT.as_nanos() * PROVEN_SHARE as u128 == WINDOW.as_nanos());

/// Proven `INIT`s waiting for their slot, one per source, served round-robin.
#[derive(Debug)]
pub struct Fair<T> {
    window: u64,
    /// Slots used in the current window.
    served: u32,
    /// Slots each source used in the current window.
    per_source: BTreeMap<Source, u32>,
    queue: VecDeque<(Source, T)>,
}

impl<T> Default for Fair<T> {
    fn default() -> Self {
        Self {
            window: 0,
            served: 0,
            per_source: BTreeMap::new(),
            queue: VecDeque::new(),
        }
    }
}

impl<T> Fair<T> {
    /// Queues `item` of `source`. A source already queued keeps its place and its item is
    /// replaced by the newer one. False when it is dropped: the source used its
    /// [`SOURCE_INITS`] this window, or the queue is full.
    pub fn offer(&mut self, now: Duration, source: Source, item: T) -> bool {
        self.roll(now);
        if self
            .per_source
            .get(&source)
            .is_some_and(|n| *n >= SOURCE_INITS)
        {
            return false;
        }
        if let Some((_, queued)) = self.queue.iter_mut().find(|(s, _)| *s == source) {
            *queued = item;
            return true;
        }
        if self.queue.len() >= MAX_QUEUED {
            return false;
        }
        self.queue.push_back((source, item));
        true
    }

    /// The next item whose slot has come, or `None`. Call until `None`.
    pub fn poll(&mut self, now: Duration) -> Option<T> {
        self.roll(now);
        while self.next_slot().is_some_and(|slot| now >= slot) {
            let (source, item) = self.queue.pop_front()?;
            let used = self.per_source.entry(source).or_default();
            // Rule 16: over its count the item goes, and the slot stays for the next one.
            if *used >= SOURCE_INITS {
                continue;
            }
            *used = used.saturating_add(1);
            self.served = self.served.saturating_add(1);
            return Some(item);
        }
        None
    }

    /// When [`Fair::poll`] next has an item, while any waits.
    pub fn deadline(&self) -> Option<Duration> {
        if self.queue.is_empty() {
            return None;
        }
        Some(
            self.next_slot()
                .unwrap_or_else(|| start(self.window.saturating_add(1))),
        )
    }

    fn next_slot(&self) -> Option<Duration> {
        (self.served < PROVEN_SHARE)
            .then(|| start(self.window).saturating_add(SLOT.saturating_mul(self.served)))
    }

    fn roll(&mut self, now: Duration) {
        let window = now.as_secs().checked_div(WINDOW.as_secs()).unwrap_or(0);
        if window != self.window {
            self.window = window;
            self.served = 0;
            self.per_source.clear();
        }
    }
}

/// When `window` starts.
fn start(window: u64) -> Duration {
    Duration::from_secs(window.saturating_mul(WINDOW.as_secs()))
}

#[cfg(test)]
mod tests;
