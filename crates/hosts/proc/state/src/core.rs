use std::collections::BTreeMap;

use lattice_proc_ipc::{
    CloseMode, ExitStatus, JournalId, JournalInfo, Offset, PROC_JOURNAL_BUDGET_MAX,
    PROC_MAX_META_BYTES, PROC_MIN_JOURNAL_BUDGET, ProcRef, ProcessInfo, Size, SpawnSpec,
};

use crate::error::StateError;
use crate::journal::{Journal, ReadPlan};
use crate::process::ProcessRecord;
use crate::record::RetainedRecord;

/// Sans-IO owner of every journal and process table of one `latticed-proc`.
#[derive(Debug, Default)]
pub struct ProcCore {
    journals: BTreeMap<JournalId, Journal>,
}

impl ProcCore {
    /// An empty core with no journals.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates journal `journal` per LP-23 and LP-24.
    ///
    /// # Errors
    ///
    /// [`StateError::InvalidBudget`] or [`StateError::InvalidMeta`] when the
    /// budget or meta is outside its bound, and [`StateError::JournalExists`]
    /// when the id is already open.
    pub fn open(
        &mut self,
        journal: JournalId,
        meta: Vec<u8>,
        budget: u64,
    ) -> Result<JournalInfo, StateError> {
        if !(PROC_MIN_JOURNAL_BUDGET..=PROC_JOURNAL_BUDGET_MAX).contains(&budget) {
            return Err(StateError::InvalidBudget);
        }
        if meta.len() > PROC_MAX_META_BYTES {
            return Err(StateError::InvalidMeta);
        }
        if self.journals.contains_key(&journal) {
            return Err(StateError::JournalExists);
        }
        let state = Journal::new(meta, budget);
        let info = state.info(journal)?;
        self.journals.insert(journal, state);
        Ok(info)
    }

    /// One journal's current bounds, meta, and process records.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn journal_info(&self, journal: &JournalId) -> Result<JournalInfo, StateError> {
        self.get(journal)?.info(*journal)
    }

    /// Every journal sorted byte-wise by journal id (LP-21, `List`).
    pub fn list(&self) -> Result<Vec<JournalInfo>, StateError> {
        self.journals
            .iter()
            .map(|(id, journal)| journal.info(*id))
            .collect()
    }

    /// Validates a spawn request against LP-31 without recording it. Lets a
    /// caller reject bad spawns before allocating OS resources.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::Closing`],
    /// [`StateError::InvalidArgv`], [`StateError::InvalidSize`],
    /// [`StateError::SpawnSlots`], [`StateError::SpawnDuplicate`],
    /// [`StateError::StaleEpoch`], or [`StateError::InvalidTemplate`] in
    /// LP-31 order.
    pub fn validate_spawn(&self, spec: &SpawnSpec) -> Result<(), StateError> {
        self.get(&spec.journal())?.validate_spawn(spec).map(|_| ())
    }

    /// Validates and records a spawn with the OS-assigned `pid`.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::Closing`],
    /// [`StateError::InvalidArgv`], [`StateError::InvalidSize`],
    /// [`StateError::SpawnSlots`], [`StateError::SpawnDuplicate`],
    /// [`StateError::StaleEpoch`], or [`StateError::InvalidTemplate`] in
    /// LP-31 order.
    pub fn spawn(&mut self, spec: &SpawnSpec, pid: u32) -> Result<ProcessInfo, StateError> {
        self.get_mut(&spec.journal())?.spawn(spec, pid)
    }

    /// Drops retained records whose start offset is below clamped `upto`.
    ///
    /// Returns the new `start_off` (LP-28).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn trim(&mut self, journal: &JournalId, upto: Offset) -> Result<Offset, StateError> {
        Ok(self.get_mut(journal)?.trim(upto))
    }

    /// Reads retained records per the LP-22 subscribe rule.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn read_from(&self, journal: &JournalId, from_off: Offset) -> Result<ReadPlan, StateError> {
        self.get(journal)?.read_from(from_off)
    }

    /// Removes an idle journal (LP-29, LP-46).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent and [`StateError::Busy`]
    /// while any recorded process is live or an adopted descendant remains.
    pub fn drop_journal(&mut self, journal: &JournalId) -> Result<(), StateError> {
        if !self.get(journal)?.drained() {
            return Err(StateError::Busy);
        }
        if self.journals.remove(journal).is_none() {
            return Err(StateError::NoSuchJournal);
        }
        Ok(())
    }

    /// Marks the journal closing and returns the effective mode (LP-44, LP-46).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn close(&mut self, journal: &JournalId, mode: CloseMode) -> Result<CloseMode, StateError> {
        Ok(self.get_mut(journal)?.close(mode))
    }

    /// The journal's closing mode, if marked.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn closing(&self, journal: &JournalId) -> Result<Option<CloseMode>, StateError> {
        Ok(self.get(journal)?.closing())
    }

    /// Whether every recorded process has exited and no adopted descendant
    /// remains, making `Wait` ready to answer (LP-45).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn wait_ready(&self, journal: &JournalId) -> Result<bool, StateError> {
        Ok(self.get(journal)?.drained())
    }

    /// Records one adopted session descendant reported by the daemon.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn adopt_descendant(&mut self, journal: &JournalId, pid: u32) -> Result<(), StateError> {
        self.get_mut(journal)?.adopt_descendant(pid);
        Ok(())
    }

    /// Clears one reaped adopted session descendant.
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`] when absent.
    pub fn reap_descendant(&mut self, journal: &JournalId, pid: u32) -> Result<(), StateError> {
        self.get_mut(journal)?.reap_descendant(pid);
        Ok(())
    }

    /// The live process record for `proc_ref` (LP-34).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::NoSuchProc`], or
    /// [`StateError::StaleEpoch`].
    pub fn live_process(
        &self,
        journal: &JournalId,
        proc_ref: ProcRef,
    ) -> Result<&ProcessRecord, StateError> {
        self.get(journal)?.live_process(proc_ref)
    }

    /// Appends one output record from a live process; empty output is not
    /// stored and returns `Ok(None)` (LP-25, LP-36).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::NoSuchProc`],
    /// [`StateError::StaleEpoch`], [`StateError::OutputTooLarge`], or a
    /// record limit error.
    pub fn append_output(
        &mut self,
        journal: &JournalId,
        proc_ref: ProcRef,
        bytes: Vec<u8>,
    ) -> Result<Option<RetainedRecord>, StateError> {
        self.get_mut(journal)?.append_output(proc_ref, bytes)
    }

    /// Marks a live process exited and appends one exit record (LP-36).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::NoSuchProc`],
    /// [`StateError::StaleEpoch`], or a record limit error.
    pub fn append_exit(
        &mut self,
        journal: &JournalId,
        proc_ref: ProcRef,
        status: ExitStatus,
    ) -> Result<RetainedRecord, StateError> {
        self.get_mut(journal)?.append_exit(proc_ref, status)
    }

    /// Updates a live process PTY size and appends one resize record (LP-34).
    ///
    /// # Errors
    ///
    /// [`StateError::NoSuchJournal`], [`StateError::NoSuchProc`],
    /// [`StateError::StaleEpoch`], [`StateError::InvalidSize`], or a record
    /// limit error.
    pub fn resize(
        &mut self,
        journal: &JournalId,
        proc_ref: ProcRef,
        size: Size,
    ) -> Result<RetainedRecord, StateError> {
        self.get_mut(journal)?.resize(proc_ref, size)
    }

    fn get(&self, journal: &JournalId) -> Result<&Journal, StateError> {
        self.journals.get(journal).ok_or(StateError::NoSuchJournal)
    }

    fn get_mut(&mut self, journal: &JournalId) -> Result<&mut Journal, StateError> {
        self.journals
            .get_mut(journal)
            .ok_or(StateError::NoSuchJournal)
    }
}
