use std::collections::BTreeMap;

use crate::error::OwnerError;
use crate::{JOURNAL_BYTES, JOURNAL_LEN};

/// Synchronous storage boundary for one stream's delta journal (SP-88).
///
/// Implementations must be deterministic and keep entries contiguous.
/// `append` receives sequence numbers in exact owner order; a correct
/// implementation never fails that ordered append. The owner performs no I/O
/// itself; storage behavior belongs to the implementation, and R3 is memory-only.
pub trait JournalStore: Send {
    /// Appends canonical encoded ops at `seq`, evicting oldest entries first.
    ///
    /// # Errors
    ///
    /// [`OwnerError::JournalSequence`] when `seq` is not the next contiguous
    /// sequence number expected by the store.
    fn append(&mut self, seq: u64, ops: &[u8]) -> Result<(), OwnerError>;

    /// Returns the canonical encoded ops for `seq`, when retained.
    fn get(&self, seq: u64) -> Option<&[u8]>;

    /// Oldest retained sequence number, or `None` when empty.
    fn oldest(&self) -> Option<u64>;

    /// Number of retained deltas.
    fn len(&self) -> usize;

    /// Whether no deltas are retained.
    fn is_empty(&self) -> bool;

    /// Sum of retained canonical encoded ops payload lengths (SP-102).
    fn bytes(&self) -> usize;
}

/// Memory-only bounded journal used by R3 (SP-88).
///
/// Entries are a `BTreeMap` from sequence number to canonical encoded op
/// batch bytes. Append order is enforced as one contiguous range. Eviction is
/// oldest-first after every append and may empty the journal when one batch
/// alone exceeds [`JOURNAL_BYTES`] (SP-103).
pub struct MemoryJournal {
    entries: BTreeMap<u64, Vec<u8>>,
    bytes: usize,
    next_seq: Option<u64>,
}

impl MemoryJournal {
    /// Creates an empty journal whose first accepted sequence number is 1.
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            bytes: 0,
            next_seq: Some(1),
        }
    }

    /// Number of retained deltas.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no deltas are retained.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Sum of retained canonical encoded ops payload lengths (SP-102).
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Oldest retained sequence number, or `None` when empty.
    pub fn oldest(&self) -> Option<u64> {
        self.entries.keys().next().copied()
    }

    /// Newest retained sequence number, or `None` when empty.
    pub fn newest(&self) -> Option<u64> {
        self.entries.keys().next_back().copied()
    }

    /// Returns the canonical encoded ops for `seq`, when retained.
    pub fn get(&self, seq: u64) -> Option<&[u8]> {
        self.entries.get(&seq).map(Vec::as_slice)
    }

    /// Appends canonical encoded ops at the next contiguous sequence number.
    ///
    /// # Errors
    ///
    /// [`OwnerError::JournalSequence`] for a non-contiguous sequence.
    pub fn try_append(&mut self, seq: u64, ops: &[u8]) -> Result<(), OwnerError> {
        if self.next_seq != Some(seq) {
            return Err(OwnerError::JournalSequence);
        }
        self.next_seq = seq.checked_add(1);
        self.bytes = self.bytes.saturating_add(ops.len());
        self.entries.insert(seq, ops.to_vec());
        self.evict();
        Ok(())
    }

    fn evict(&mut self) {
        while self.entries.len() > JOURNAL_LEN || self.bytes > JOURNAL_BYTES {
            let Some(oldest) = self.oldest() else {
                break;
            };
            if let Some(ops) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(ops.len());
            }
        }
    }
}

impl Default for MemoryJournal {
    fn default() -> Self {
        Self::new()
    }
}

impl JournalStore for MemoryJournal {
    fn append(&mut self, seq: u64, ops: &[u8]) -> Result<(), OwnerError> {
        self.try_append(seq, ops)
    }

    fn get(&self, seq: u64) -> Option<&[u8]> {
        Self::get(self, seq)
    }

    fn oldest(&self) -> Option<u64> {
        Self::oldest(self)
    }

    fn len(&self) -> usize {
        Self::len(self)
    }

    fn is_empty(&self) -> bool {
        Self::is_empty(self)
    }

    fn bytes(&self) -> usize {
        Self::bytes(self)
    }
}
