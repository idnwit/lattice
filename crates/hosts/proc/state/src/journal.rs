use std::collections::{BTreeMap, BTreeSet, VecDeque};

use lattice_proc_ipc::{
    CloseMode, EntryKind, JournalId, JournalInfo, Offset, ProcId, ProcRef, Seq,
};

use crate::error::StateError;
use crate::process::ProcessRecord;
use crate::record::{RetainedRecord, decode_record, encode_record};

/// Process slots per journal, exited ones included until `Drop` (LP-31).
pub const PROC_SLOTS: usize = lattice_proc_ipc::PROC_SLOTS;

/// Largest output payload of one stored record (LP-36, PR-51): 16 KiB.
pub const PROC_OUTPUT_CHUNK_MAX_BYTES: usize = 16_384;

/// Exact retained output-tail bound per journal (PR-53): 16 MiB.
pub const PROC_OUTPUT_TAIL_MAX_BYTES: u64 = 16_777_216;

#[derive(Debug)]
pub(crate) struct StoredEntry {
    start_off: Offset,
    seq: Seq,
    bytes: Vec<u8>,
}

/// One retained read plan returned by LP-22 subscribe reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadPlan {
    gap: Option<Offset>,
    records: Vec<RetainedRecord>,
}

impl ReadPlan {
    pub(crate) fn new(gap: Option<Offset>, records: Vec<RetainedRecord>) -> Self {
        Self { gap, records }
    }

    /// `Some(start_off)` when the clamped offset preceded retained history.
    pub fn gap(&self) -> Option<Offset> {
        self.gap
    }

    /// Retained records in sequence order.
    pub fn records(&self) -> &[RetainedRecord] {
        &self.records
    }
}

/// In-memory journal and process table of one instance.
#[derive(Debug)]
pub(crate) struct Journal {
    pub(crate) meta: Vec<u8>,
    pub(crate) budget: u64,
    pub(crate) start_off: Offset,
    pub(crate) end_off: Offset,
    pub(crate) start_seq: Seq,
    pub(crate) next_seq: Seq,
    pub(crate) kept_bytes: u64,
    entries: VecDeque<StoredEntry>,
    pub(crate) procs: BTreeMap<ProcId, ProcessRecord>,
    pub(crate) closing: Option<CloseMode>,
    pub(crate) descendants: BTreeSet<u32>,
}

impl Journal {
    pub(crate) fn new(meta: Vec<u8>, budget: u64) -> Self {
        Self {
            meta,
            budget,
            start_off: Offset::new(0),
            end_off: Offset::new(0),
            start_seq: Seq::new(0),
            next_seq: Seq::new(0),
            kept_bytes: 0,
            entries: VecDeque::new(),
            procs: BTreeMap::new(),
            closing: None,
            descendants: BTreeSet::new(),
        }
    }

    pub(crate) fn append(
        &mut self,
        proc_ref: ProcRef,
        event: EntryKind,
    ) -> Result<Option<RetainedRecord>, StateError> {
        if let EntryKind::Output { bytes } = &event {
            if bytes.is_empty() {
                return Ok(None);
            }
            if bytes.len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
                return Err(StateError::OutputTooLarge);
            }
        }
        let seq = self.next_seq;
        let encoded = encode_record(seq, proc_ref, &event)?;
        let len = u64_len(encoded.len())?;
        if len > self.budget {
            return Err(StateError::RecordTooLarge);
        }
        let offset = self.end_off;
        let new_end = Offset::new(
            offset
                .raw()
                .checked_add(len)
                .ok_or(StateError::RecordTooLarge)?,
        );
        let new_next = Seq::new(seq.raw().checked_add(1).ok_or(StateError::RecordTooLarge)?);
        self.make_room(len)?;
        self.kept_bytes = self
            .kept_bytes
            .checked_add(len)
            .ok_or(StateError::RecordTooLarge)?;
        let record = RetainedRecord::new(offset, seq, proc_ref, event, encoded.clone());
        self.entries.push_back(StoredEntry {
            start_off: offset,
            seq,
            bytes: encoded,
        });
        self.end_off = new_end;
        self.next_seq = new_next;
        self.sync_start();
        Ok(Some(record))
    }

    fn make_room(&mut self, len: u64) -> Result<(), StateError> {
        loop {
            let total = self
                .kept_bytes
                .checked_add(len)
                .ok_or(StateError::RecordTooLarge)?;
            if total <= self.budget {
                return Ok(());
            }
            let Some(old) = self.entries.pop_front() else {
                return Err(StateError::RecordTooLarge);
            };
            let old_len = u64_len(old.bytes.len())?;
            self.kept_bytes = self.kept_bytes.saturating_sub(old_len);
        }
    }

    fn sync_start(&mut self) {
        match self.entries.front() {
            Some(front) => {
                self.start_off = front.start_off;
                self.start_seq = front.seq;
            }
            None => {
                self.start_off = self.end_off;
                self.start_seq = self.next_seq;
            }
        }
    }

    pub(crate) fn trim(&mut self, upto: Offset) -> Offset {
        let target = upto.raw().min(self.end_off.raw());
        if target <= self.start_off.raw() {
            return self.start_off;
        }
        while self
            .entries
            .front()
            .is_some_and(|front| front.start_off.raw() < target)
        {
            if let Some(old) = self.entries.pop_front() {
                let old_len = u64::try_from(old.bytes.len()).unwrap_or(u64::MAX);
                self.kept_bytes = self.kept_bytes.saturating_sub(old_len);
            }
        }
        self.sync_start();
        self.start_off
    }

    pub(crate) fn read_from(&self, from_off: Offset) -> Result<ReadPlan, StateError> {
        let clamp = from_off.raw().min(self.end_off.raw());
        let gap = if clamp < self.start_off.raw() {
            Some(self.start_off)
        } else {
            None
        };
        let mut records = Vec::new();
        for entry in &self.entries {
            if entry.start_off.raw() >= clamp {
                records.push(self.decode_entry(entry)?);
            }
        }
        Ok(ReadPlan::new(gap, records))
    }

    fn decode_entry(&self, entry: &StoredEntry) -> Result<RetainedRecord, StateError> {
        let (seq, proc_ref, kind) = decode_record(&entry.bytes)?;
        if seq != entry.seq {
            return Err(StateError::Corrupt);
        }
        Ok(RetainedRecord::new(
            entry.start_off,
            seq,
            proc_ref,
            kind,
            entry.bytes.clone(),
        ))
    }

    pub(crate) fn info(&self, journal: JournalId) -> Result<JournalInfo, StateError> {
        let processes = self.procs.values().map(ProcessRecord::to_info).collect();
        JournalInfo::try_new(
            journal,
            self.meta.clone(),
            self.start_off,
            self.end_off,
            self.start_seq,
            self.next_seq,
            processes,
        )
        .map_err(|_| StateError::Corrupt)
    }

    pub(crate) fn close(&mut self, mode: CloseMode) -> CloseMode {
        let effective = match (self.closing, mode) {
            (Some(CloseMode::Kill), _) | (_, CloseMode::Kill) => CloseMode::Kill,
            _ => CloseMode::Close,
        };
        self.closing = Some(effective);
        effective
    }

    pub(crate) fn closing(&self) -> Option<CloseMode> {
        self.closing
    }

    pub(crate) fn drained(&self) -> bool {
        self.descendants.is_empty() && self.procs.values().all(|record| record.exit().is_some())
    }

    pub(crate) fn adopt_descendant(&mut self, pid: u32) {
        self.descendants.insert(pid);
    }

    pub(crate) fn reap_descendant(&mut self, pid: u32) {
        self.descendants.remove(&pid);
    }
}

fn u64_len(len: usize) -> Result<u64, StateError> {
    u64::try_from(len).map_err(|_| StateError::RecordTooLarge)
}
