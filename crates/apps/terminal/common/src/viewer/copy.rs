//! Gathers the rows of a copied selection (TV-28, TV-31, TV-32). It keeps its
//! own rows, so a selection larger than the cache can still be copied.

use std::collections::BTreeMap;

use lattice_terminal_emulator::MAX_CLIPBOARD_TEXT_BYTES;

use super::cache::CachedRow;
use super::selection::{self, Selection};
use crate::query_wire::PageRow;

/// Title and body of the notice for a copy that lost its rows or came too late
/// (TV-54, TV-55).
pub(super) const LOST_NOTICE: (&str, &str) = (
    "Selection not copied",
    "Some of the selected text is no longer available.",
);

/// Title and body of the notice for a copy over the limit (TV-32).
pub(super) const TOO_LARGE_NOTICE: (&str, &str) =
    ("Selection not copied", "The selected text is over 64 KB.");

/// One copy in progress.
#[derive(Debug)]
pub(super) struct CopyJob {
    /// Tells a page of this copy from one of a replaced copy (TV-53).
    pub(super) id: u64,
    selection: Selection,
    rows: BTreeMap<u64, CachedRow>,
    bytes: usize,
}

/// What a copy needs next.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CopyStep {
    /// A page ending before this sequence.
    Fetch(u64),
    /// The text to write.
    Write(String),
    /// The text is over the limit.
    TooLarge,
}

impl CopyJob {
    pub(super) fn new(id: u64, selection: Selection) -> Self {
        Self {
            id,
            selection,
            rows: BTreeMap::new(),
            bytes: 0,
        }
    }

    /// Takes a row of the selection; rows outside it are ignored.
    pub(super) fn add(&mut self, id: u64, row: CachedRow) {
        let (start, end) = self.selection.ordered();
        if id < start.row || id > end.row || self.rows.contains_key(&id) {
            return;
        }
        // Trimmed, a row alone is never longer than its part of the text.
        let text = selection::row_text(self.selection, id, &row, None);
        self.bytes += text.trim_end_matches(' ').len();
        self.rows.insert(id, row);
    }

    /// Takes a page; true when it brought a missing row.
    pub(super) fn add_page(&mut self, page: &[PageRow]) -> bool {
        let before = self.rows.len();
        for PageRow {
            seq,
            row,
            wrap_width,
        } in page
        {
            let row = CachedRow {
                row: row.clone(),
                wrap_width: *wrap_width,
            };
            self.add(*seq, row);
        }
        self.rows.len() > before
    }

    pub(super) fn step(&self) -> CopyStep {
        if self.bytes > MAX_CLIPBOARD_TEXT_BYTES {
            return CopyStep::TooLarge;
        }
        let (start, end) = self.selection.ordered();
        if let Some(missing) = (start.row..=end.row)
            .rev()
            .find(|id| !self.rows.contains_key(id))
        {
            return CopyStep::Fetch(missing + 1);
        }
        let text = selection::text(self.selection, &self.rows);
        if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
            CopyStep::TooLarge
        } else {
            CopyStep::Write(text)
        }
    }
}
