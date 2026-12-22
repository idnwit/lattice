use std::collections::VecDeque;

use lattice_terminal_grid::Row;

use crate::bounds::{MAX_SCROLLBACK_PAGE, MAX_SCROLLBACK_ROWS};
use crate::error::EmulatorError;

/// Synced scrollback metadata: epoch and the contiguous sequence interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollbackMeta {
    epoch: u64,
    oldest_seq: u64,
    next_seq: u64,
}

impl ScrollbackMeta {
    /// Current scrollback epoch; increments on `ESC[3J` outside the alternate screen.
    pub const fn epoch(self) -> u64 {
        self.epoch
    }

    /// Lowest retained sequence number; equals `next_seq` when empty.
    pub const fn oldest_seq(self) -> u64 {
        self.oldest_seq
    }

    /// Sequence number assigned to the next scrolled-off row.
    pub const fn next_seq(self) -> u64 {
        self.next_seq
    }
}

/// One scrollback row with its stable sequence number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackRow {
    seq: u64,
    row: Row,
    wrap_width: u32,
}

impl ScrollbackRow {
    /// Constructs a scrollback row record.
    pub(crate) const fn new(seq: u64, row: Row, wrap_width: u32) -> Self {
        Self {
            seq,
            row,
            wrap_width,
        }
    }

    /// Column count at which this row auto-wrapped into the next, or `0`.
    pub const fn wrap_width(&self) -> u32 {
        self.wrap_width
    }

    /// Stable sequence number of this row.
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Canonical row encoding of this scrollback row.
    pub const fn row(&self) -> &Row {
        &self.row
    }
}

/// One ascending scrollback page below the requested sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScrollbackPage {
    rows: Vec<ScrollbackRow>,
    has_more: bool,
}

impl ScrollbackPage {
    /// Rows in ascending sequence order.
    pub fn rows(&self) -> &[ScrollbackRow] {
        &self.rows
    }

    /// True when an older retained row exists below this page.
    pub const fn has_more(&self) -> bool {
        self.has_more
    }
}

/// Runner-private bounded ring of immutable canonical scrollback rows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScrollbackRing {
    rows: VecDeque<ScrollbackRow>,
    epoch: u64,
    oldest_seq: u64,
    next_seq: u64,
}

impl ScrollbackRing {
    /// Appends one row, assigning `next_seq` and dropping the oldest on overflow.
    pub(crate) fn push(&mut self, row: Row, wrap_width: u32) {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        self.rows
            .push_back(ScrollbackRow::new(seq, row, wrap_width));
        while self.rows.len() > MAX_SCROLLBACK_ROWS {
            self.rows.pop_front();
            self.oldest_seq = self.oldest_seq.saturating_add(1);
        }
    }

    /// The newest row no longer continues into the screen.
    pub(crate) fn unwrap_newest(&mut self) {
        if let Some(row) = self.rows.back_mut() {
            row.wrap_width = 0;
        }
    }

    /// Clears retained rows and increments the epoch; sequences keep increasing.
    pub(crate) fn clear(&mut self) {
        self.rows.clear();
        self.epoch = self.epoch.saturating_add(1);
        self.oldest_seq = self.next_seq;
    }

    /// Current metadata snapshot.
    pub(crate) fn meta(&self) -> ScrollbackMeta {
        ScrollbackMeta {
            epoch: self.epoch,
            oldest_seq: self.oldest_seq,
            next_seq: self.next_seq,
        }
    }

    /// Returns the newest page of retained rows below `before_seq` in ascending order.
    pub(crate) fn before(
        &self,
        epoch: u64,
        before_seq: u64,
        limit: u32,
    ) -> Result<ScrollbackPage, EmulatorError> {
        let limit = validate_limit(limit)?;
        if epoch != self.epoch {
            return Err(EmulatorError::BadEpoch);
        }
        let before = before_seq.min(self.next_seq);
        if before <= self.oldest_seq {
            return Ok(ScrollbackPage {
                rows: Vec::new(),
                has_more: false,
            });
        }
        let available = before.saturating_sub(self.oldest_seq);
        let has_more = available > limit as u64;
        let start_seq = if has_more {
            before.saturating_sub(limit as u64)
        } else {
            self.oldest_seq
        };
        let start = usize::try_from(start_seq.saturating_sub(self.oldest_seq))
            .map_err(|_| EmulatorError::BadRequest)?;
        let end = usize::try_from(before.saturating_sub(self.oldest_seq))
            .map_err(|_| EmulatorError::BadRequest)?;
        let rows = self
            .rows
            .iter()
            .skip(start)
            .take(end.saturating_sub(start))
            .cloned()
            .collect();
        Ok(ScrollbackPage { rows, has_more })
    }
}

fn validate_limit(limit: u32) -> Result<usize, EmulatorError> {
    let value = usize::try_from(limit).map_err(|_| EmulatorError::BadRequest)?;
    if value == 0 || value > MAX_SCROLLBACK_PAGE {
        return Err(EmulatorError::BadRequest);
    }
    Ok(value)
}
