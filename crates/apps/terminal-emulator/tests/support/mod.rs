//! Shared observation helper for chunk-invariance and property tests.

use lattice_terminal_emulator::Emulator;
use lattice_terminal_grid::{Row, encode_snapshot};

/// Observable state after feeding one byte stream.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Obs {
    /// Canonical snapshot bytes.
    pub snapshot: Vec<u8>,
    /// Sanitized window title.
    pub title: String,
    /// Mode flags and mouse strings.
    pub modes: (&'static str, &'static str, bool, bool, bool, bool),
    /// Scrollback epoch and sequence interval.
    pub meta: (u64, u64, u64),
    /// Descending pages of `(seq, row)`.
    pub pages: Vec<Vec<(u64, Row)>>,
    /// Drained reply bytes.
    pub replies: Vec<u8>,
}

/// Captures the observable state and drains replies.
pub(crate) fn observe(emulator: &mut Emulator) -> Obs {
    let snapshot = encode_snapshot(&emulator.snapshot().expect("snapshot"));
    let title = emulator.title().to_owned();
    let modes = (
        emulator.mouse_mode().as_str(),
        emulator.mouse_encoding().as_str(),
        emulator.application_cursor(),
        emulator.application_keypad(),
        emulator.bracketed_paste(),
        emulator.sync_update_open(),
    );
    let meta = emulator.scrollback_meta();
    let meta_tuple = (meta.epoch(), meta.oldest_seq(), meta.next_seq());
    let mut pages = Vec::new();
    let mut before = meta.next_seq();
    loop {
        let page = emulator
            .scrollback_before(meta.epoch(), before, 64)
            .expect("valid scrollback query");
        let Some(first) = page.rows().first() else {
            break;
        };
        let rows: Vec<(u64, Row)> = page
            .rows()
            .iter()
            .map(|row| (row.seq(), row.row().clone()))
            .collect();
        let first_seq = first.seq();
        pages.push(rows);
        if !page.has_more() || first_seq == 0 {
            break;
        }
        before = first_seq;
    }
    let replies = emulator.take_replies();
    Obs {
        snapshot,
        title,
        modes,
        meta: meta_tuple,
        pages,
        replies,
    }
}
