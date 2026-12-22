//! Bounded history rows of one viewer (TV-15 to TV-18).

use std::collections::BTreeMap;
use std::ops::Range;

use lattice_terminal_grid::Row;

use super::viewport::Frame;
use crate::query_wire::PageRow;

/// History rows kept by one viewer.
pub(super) const MAX_CACHED_ROWS: usize = 2048;
/// Rows asked for by one page request.
pub(super) const PAGE_ROWS: u32 = 64;

/// One cached history row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CachedRow {
    pub(super) row: Row,
    pub(super) wrap_width: u32,
}

/// History rows by sequence number.
#[derive(Debug, Default)]
pub(super) struct Cache {
    rows: BTreeMap<u64, CachedRow>,
}

impl Cache {
    pub(super) fn get(&self, seq: u64) -> Option<&CachedRow> {
        self.rows.get(&seq)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
    }

    /// Forgets rows the runner no longer retains.
    pub(super) fn drop_below(&mut self, oldest_seq: u64) {
        self.rows = self.rows.split_off(&oldest_seq);
    }

    /// Forgets row `seq` if it says it wrapped, so that it is asked again.
    pub(super) fn drop_wrapped(&mut self, seq: Option<u64>) {
        if let Some(seq) = seq
            && self.rows.get(&seq).is_some_and(|row| row.wrap_width > 0)
        {
            self.rows.remove(&seq);
        }
    }

    /// Stores a page, then evicts the rows farthest from `shown`. True when
    /// the page held a row that was not cached.
    pub(super) fn insert(&mut self, page: Vec<PageRow>, shown: Range<u64>) -> bool {
        let mut added = false;
        for PageRow {
            seq,
            row,
            wrap_width,
        } in page
        {
            let cached = CachedRow { row, wrap_width };
            added |= self.rows.insert(seq, cached).is_none();
        }
        while self.rows.len() > MAX_CACHED_ROWS {
            self.evict_farthest(&shown);
        }
        added
    }

    fn evict_farthest(&mut self, shown: &Range<u64>) {
        let distance = |seq: u64| {
            let below = shown.start.saturating_sub(seq);
            below.max(seq.saturating_sub(shown.end.saturating_sub(1)))
        };
        let first = self.rows.keys().next().map(|seq| distance(*seq));
        let last = self.rows.keys().next_back().map(|seq| distance(*seq));
        if first >= last {
            self.rows.pop_first();
        } else {
            self.rows.pop_last();
        }
    }

    /// The `before_seq` of the next page wanted for `shown`: first the rows it
    /// lacks, then older rows while less than one viewport is cached above.
    pub(super) fn wanted(&self, shown: Range<u64>, frame: Frame) -> Option<u64> {
        let history = shown.start.max(frame.oldest_seq)..shown.end.min(frame.next_seq);
        if let Some(missing) = history.rev().find(|seq| !self.rows.contains_key(seq)) {
            return Some(missing + 1);
        }
        let viewport = shown.end.saturating_sub(shown.start);
        let mut seq = shown.start;
        let mut above = 0;
        while above < viewport && seq > frame.oldest_seq {
            if !self.rows.contains_key(&(seq - 1)) {
                return Some(seq);
            }
            seq -= 1;
            above += 1;
        }
        None
    }
}
