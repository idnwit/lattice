//! Neutral snapshot records of one daemon journal and its process table.

use lattice_proc_ipc::{EntryKind, ExitStatus, ProcessInfo, TemplateName};
use lattice_wasm_runtime::{PROC_OUTPUT_CHUNK_MAX_BYTES, ProcessError};

/// Exit status of one snapshot record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitSnapshot {
    /// Normal exit code.
    Code(i32),
    /// Terminating signal number.
    Signal(i32),
}

impl ExitSnapshot {
    /// Converts a daemon exit status.
    pub(crate) fn from_ipc(status: ExitStatus) -> Self {
        match status {
            ExitStatus::Code(code) => Self::Code(code),
            ExitStatus::Signal(signal) => Self::Signal(signal),
        }
    }
}

/// One daemon process-table record (LP-21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessSnapshot {
    proc: u64,
    epoch: u64,
    template: String,
    pid: u32,
    cols: u16,
    rows: u16,
    exit: Option<ExitSnapshot>,
}

impl ProcessSnapshot {
    /// Validates one process record.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] for a zero id or epoch, invalid
    /// template name, or out-of-range PTY size.
    pub fn try_new(
        proc: u64,
        epoch: u64,
        template: String,
        pid: u32,
        cols: u16,
        rows: u16,
        exit: Option<ExitSnapshot>,
    ) -> Result<Self, ProcessError> {
        if proc == 0 || epoch == 0 {
            return Err(ProcessError::InvalidTemplate);
        }
        TemplateName::try_new(template.clone()).map_err(|_| ProcessError::InvalidTemplate)?;
        lattice_proc_ipc::Size::try_new(cols, rows).map_err(|_| ProcessError::SizeOutOfRange)?;
        Ok(Self {
            proc,
            epoch,
            template,
            pid,
            cols,
            rows,
            exit,
        })
    }

    /// Converts one daemon process record.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] when a daemon record violates the
    /// shared process bounds.
    pub(crate) fn from_info(info: &ProcessInfo) -> Result<Self, ProcessError> {
        Self::try_new(
            info.proc().raw(),
            info.epoch().raw(),
            info.template().as_str().to_owned(),
            info.pid(),
            info.size().cols(),
            info.size().rows(),
            info.exit().map(ExitSnapshot::from_ipc),
        )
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

    /// PTY columns.
    pub const fn cols(&self) -> u16 {
        self.cols
    }

    /// PTY rows.
    pub const fn rows(&self) -> u16 {
        self.rows
    }

    /// Exit status once ended.
    pub const fn exit(&self) -> Option<ExitSnapshot> {
        self.exit
    }
}

/// One retained journal entry snapshot (PR-52).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntrySnapshot {
    pub(crate) seq: u64,
    pub(crate) proc: u64,
    pub(crate) epoch: u64,
    pub(crate) kind: EntrySnapshotKind,
}

impl EntrySnapshot {
    /// Validates one entry snapshot.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] for a zero process or epoch,
    /// empty or oversized output, or invalid resize size.
    pub fn try_new(
        seq: u64,
        proc: u64,
        epoch: u64,
        kind: EntrySnapshotKind,
    ) -> Result<Self, ProcessError> {
        if proc == 0 || epoch == 0 {
            return Err(ProcessError::InvalidTemplate);
        }
        match &kind {
            EntrySnapshotKind::Output { bytes } => {
                if bytes.is_empty() || bytes.len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
                    return Err(ProcessError::InvalidTemplate);
                }
            }
            EntrySnapshotKind::Exit { .. } => {}
            EntrySnapshotKind::Resize { cols, rows } => {
                lattice_proc_ipc::Size::try_new(*cols, *rows)
                    .map_err(|_| ProcessError::SizeOutOfRange)?;
            }
        }
        Ok(Self {
            seq,
            proc,
            epoch,
            kind,
        })
    }

    /// Converts one daemon entry kind with its journal coordinates.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] when the entry violates bounds.
    pub(crate) fn from_ipc(
        seq: u64,
        proc: u64,
        epoch: u64,
        kind: &EntryKind,
    ) -> Result<Self, ProcessError> {
        let kind = match kind {
            EntryKind::Output { bytes } => EntrySnapshotKind::Output {
                bytes: bytes.clone(),
            },
            EntryKind::Exit { status } => EntrySnapshotKind::Exit {
                status: ExitSnapshot::from_ipc(*status),
            },
            EntryKind::Resize { size } => EntrySnapshotKind::Resize {
                cols: size.cols(),
                rows: size.rows(),
            },
        };
        Self::try_new(seq, proc, epoch, kind)
    }

    /// Contiguous journal sequence number.
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Source process id.
    pub const fn proc(&self) -> u64 {
        self.proc
    }

    /// Source process epoch.
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Entry payload.
    pub const fn kind(&self) -> &EntrySnapshotKind {
        &self.kind
    }
}

/// Retained entry payload kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntrySnapshotKind {
    /// Raw PTY output chunk.
    Output {
        /// Output bytes.
        bytes: Vec<u8>,
    },
    /// Process exit status.
    Exit {
        /// How the process ended.
        status: ExitSnapshot,
    },
    /// PTY resize.
    Resize {
        /// New columns.
        cols: u16,
        /// New rows.
        rows: u16,
    },
}

/// One pre-subscription snapshot of a daemon journal (PR-55, WH-58).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoverySnapshot {
    pub(crate) start_off: u64,
    pub(crate) end_off: u64,
    pub(crate) start_seq: u64,
    pub(crate) next_seq: u64,
    pub(crate) processes: Vec<ProcessSnapshot>,
    pub(crate) entries: Vec<EntrySnapshot>,
    pub(crate) gap: bool,
}

impl RecoverySnapshot {
    /// Builds a snapshot after validating offsets, sequences, and process
    /// table order.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] when bounds or ordering fail.
    pub fn try_new(
        start_off: u64,
        end_off: u64,
        start_seq: u64,
        next_seq: u64,
        processes: Vec<ProcessSnapshot>,
        entries: Vec<EntrySnapshot>,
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

    /// Sorted daemon process-table records.
    pub fn processes(&self) -> &[ProcessSnapshot] {
        &self.processes
    }

    /// Retained entries in sequence order.
    pub fn entries(&self) -> &[EntrySnapshot] {
        &self.entries
    }

    /// Whether a gap was observed or a prefix was trimmed.
    pub const fn gap(&self) -> bool {
        self.gap
    }
}
