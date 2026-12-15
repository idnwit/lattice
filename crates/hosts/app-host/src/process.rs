//! Process journal recovery snapshots and process host adapter context
//! consumed by the app host (PR-55, PR-56, WH-56, WH-58).

use lattice_wasm_runtime::{
    ExitStatus, MAX_PTY_COLS, MAX_PTY_ROWS, ProcRef, ProcessError, ProcessEvent, Size,
};

/// Explicit close mode for pane and scoped process-using instances
/// (PR-29, PR-31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneCloseMode {
    /// Graceful close: daemon `Close` mode 0 (`SIGHUP`).
    Close,
    /// Explicit kill: daemon `Close` mode 1 (`SIGKILL`).
    Kill,
}

/// Fresh retained journal snapshot source used by live runner recovery
/// (IDR-28, PR-55).
pub trait ProcessRecoverySource {
    /// Reads the current daemon journal snapshot for `iid`.
    fn fresh_recovery(&mut self, iid: &str) -> Option<ProcessRecovery>;
}

/// One daemon process-table record used to map replay spawn calls (PR-55).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRecord {
    proc: u64,
    epoch: u64,
    template: String,
    pid: u32,
    size: Size,
    exit: Option<ExitStatus>,
}

impl ProcessRecord {
    /// Validates one daemon process-table record.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] for a zero proc or epoch or an
    /// empty template name, and [`ProcessError::SizeOutOfRange`] for an
    /// out-of-range PTY size.
    pub fn try_new(
        proc: u64,
        epoch: u64,
        template: String,
        pid: u32,
        cols: u16,
        rows: u16,
        exit: Option<ExitStatus>,
    ) -> Result<Self, ProcessError> {
        if proc == 0 || epoch == 0 || template.is_empty() {
            return Err(ProcessError::InvalidTemplate);
        }
        if cols == 0 || cols > MAX_PTY_COLS || rows == 0 || rows > MAX_PTY_ROWS {
            return Err(ProcessError::SizeOutOfRange);
        }
        let size = Size::try_new(cols, rows).map_err(|_| ProcessError::SizeOutOfRange)?;
        Ok(Self {
            proc,
            epoch,
            template,
            pid,
            size,
            exit,
        })
    }

    /// Process id.
    pub const fn proc(&self) -> u64 {
        self.proc
    }

    /// Process epoch.
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Stored template name.
    pub fn template(&self) -> &str {
        &self.template
    }

    /// OS pid.
    pub const fn pid(&self) -> u32 {
        self.pid
    }

    /// PTY size.
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Exit status once ended.
    pub const fn exit(&self) -> Option<ExitStatus> {
        self.exit
    }
}

/// One retained journal entry prepared for replay or live delivery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessEntry {
    seq: u64,
    event: ProcessEvent,
}

impl ProcessEntry {
    /// Validates one retained entry carrying an output, exit, or resize
    /// event.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] for a gap event, and the bounds
    /// error of [`lattice_wasm_runtime::validate_process_event`].
    pub fn try_new(seq: u64, event: ProcessEvent) -> Result<Self, ProcessError> {
        if matches!(event, ProcessEvent::Gap) {
            return Err(ProcessError::InvalidTemplate);
        }
        lattice_wasm_runtime::validate_process_event(&event)
            .map_err(|_| ProcessError::InvalidTemplate)?;
        Ok(Self { seq, event })
    }
}

/// Snapshot of one daemon journal at recovery time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessRecovery {
    start_off: u64,
    end_off: u64,
    start_seq: u64,
    next_seq: u64,
    processes: Vec<ProcessRecord>,
    entries: Vec<ProcessEntry>,
    gap: bool,
}

impl ProcessRecovery {
    /// Validates offsets, fences, process table ordering, and entry order.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] when bounds or ordering fail.
    pub fn try_new(
        start_off: u64,
        end_off: u64,
        start_seq: u64,
        next_seq: u64,
        processes: Vec<ProcessRecord>,
        entries: Vec<ProcessEntry>,
        gap: bool,
    ) -> Result<Self, ProcessError> {
        if start_off > end_off || start_seq > next_seq {
            return Err(ProcessError::InvalidTemplate);
        }
        if !processes
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.proc < b.proc))
        {
            return Err(ProcessError::InvalidTemplate);
        }
        if !entries
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.seq < b.seq))
        {
            return Err(ProcessError::InvalidTemplate);
        }
        Ok(Self {
            start_off,
            end_off,
            start_seq,
            next_seq,
            processes,
            entries,
            gap,
        })
    }

    /// Oldest kept offset.
    pub const fn start_off(&self) -> u64 {
        self.start_off
    }

    /// Exclusive end offset at snapshot time.
    pub const fn end_off(&self) -> u64 {
        self.end_off
    }

    /// Oldest kept sequence.
    pub const fn start_seq(&self) -> u64 {
        self.start_seq
    }

    /// Next sequence at snapshot time.
    pub const fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// Daemon process-table records sorted ascending by proc.
    pub fn processes(&self) -> &[ProcessRecord] {
        &self.processes
    }

    /// Retained entries in sequence order.
    pub fn entries(&self) -> &[ProcessEntry] {
        &self.entries
    }

    /// Whether a trim gap or dropped prefix was observed.
    pub const fn gap(&self) -> bool {
        self.gap
    }

    /// Whether replay enters degraded after running (PR-67, WH-60).
    pub(crate) const fn degraded(&self) -> bool {
        self.start_off > 0 || self.gap
    }

    /// Retained entries whose `(proc, epoch)` matches a table record, in
    /// sequence order (PR-55, PR-68).
    pub(crate) fn replay_events(&self) -> Vec<ProcessEvent> {
        let mut events = Vec::new();
        for entry in &self.entries {
            if let Some(reference) = event_proc_ref(&entry.event)
                && self.maps(reference)
            {
                events.push(entry.event.clone());
            }
        }
        events
    }

    fn maps(&self, reference: ProcRef) -> bool {
        self.processes
            .iter()
            .any(|record| record.proc == reference.proc() && record.epoch == reference.epoch())
    }
}

fn event_proc_ref(event: &ProcessEvent) -> Option<ProcRef> {
    match event {
        ProcessEvent::Output(output) => Some(output.proc()),
        ProcessEvent::Exit(exit) => Some(exit.proc()),
        ProcessEvent::Resize(resize) => Some(resize.proc()),
        ProcessEvent::Gap => None,
    }
}
