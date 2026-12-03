//! The proven share as a fair queue (16-link-handshake.md, rules 14, 16, 17): one waiting
//! `INIT` per source, served round-robin, one slot every 15.625 ms.

use crate::budget::{PROVEN_SHARE, SOURCE_INITS, WINDOW, window_of};
use crate::origin::Source;
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

/// Queued sources at most: more could never all be served in one window.
const MAX_QUEUED: usize = 64;
/// One slot every `WINDOW / PROVEN_SHARE`.
const SLOT: Duration = Duration::from_nanos(15_625_000);
const _: () = assert!(SLOT.as_nanos() * PROVEN_SHARE as u128 == WINDOW.as_nanos());

/// Proven `INIT`s waiting for their slot.
#[derive(Debug)]
pub struct Fair<T> {
    window: u64,
    /// Slots used in the window, in all and by each source.
    served: u32,
    per_source: BTreeMap<Source, u32>,
    queue: VecDeque<(Source, T)>,
}

impl<T> Default for Fair<T> {
    fn default() -> Self {
        let (per_source, queue) = (BTreeMap::new(), VecDeque::new());
        Self {
            window: 0,
            served: 0,
            per_source,
            queue,
        }
    }
}

impl<T> Fair<T> {
    /// Queues `item`; a source already queued keeps its place with the newer item. False
    /// when dropped: the source used its [`SOURCE_INITS`] this window, or the queue is full.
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
        } else if self.queue.len() < MAX_QUEUED {
            self.queue.push_back((source, item));
        } else {
            return false;
        }
        true
    }

    /// The next item whose slot has come. Call until `None`.
    pub fn poll(&mut self, now: Duration) -> Option<T> {
        self.roll(now);
        while self.next_slot().is_some_and(|slot| now >= slot) {
            let (source, item) = self.queue.pop_front()?;
            let used = self.per_source.entry(source).or_default();
            // Rule 16: over its count the item goes, and the slot stays for the next one.
            if *used < SOURCE_INITS {
                *used = used.saturating_add(1);
                self.served = self.served.saturating_add(1);
                return Some(item);
            }
        }
        None
    }

    /// When [`Fair::poll`] next has an item, while any waits.
    pub fn deadline(&self) -> Option<Duration> {
        let next = self
            .next_slot()
            .unwrap_or_else(|| start(self.window.saturating_add(1)));
        (!self.queue.is_empty()).then_some(next)
    }

    fn next_slot(&self) -> Option<Duration> {
        let at = start(self.window).saturating_add(SLOT.saturating_mul(self.served));
        (self.served < PROVEN_SHARE).then_some(at)
    }

    fn roll(&mut self, now: Duration) {
        let window = window_of(now);
        if window != self.window {
            (self.window, self.served) = (window, 0);
            self.per_source.clear();
        }
    }
}

fn start(window: u64) -> Duration {
    Duration::from_secs(window.saturating_mul(WINDOW.as_secs()))
}

#[cfg(test)]
mod tests;
