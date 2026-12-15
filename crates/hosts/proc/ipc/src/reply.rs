use crate::bounds::{PROC_MAX_META_BYTES, PROC_SLOTS};
use crate::error::ErrorCode;
use crate::ids::{Epoch, JournalId, Offset, ProcId, ProcRef, Seq};
use crate::tags::tag;
use crate::types::{EntryKind, ExitStatus, Size, TemplateName};
use lattice_proc_wire::FrameError;

/// One process record of a journal (`0x16`, LP-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    proc: ProcId,
    epoch: Epoch,
    template: TemplateName,
    pid: u32,
    size: Size,
    exit: Option<ExitStatus>,
}

impl ProcessInfo {
    /// Builds a process record; `exit` is `None` while the process is live.
    pub fn new(
        proc: ProcId,
        epoch: Epoch,
        template: TemplateName,
        pid: u32,
        size: Size,
        exit: Option<ExitStatus>,
    ) -> Self {
        Self {
            proc,
            epoch,
            template,
            pid,
            size,
            exit,
        }
    }

    /// The process id.
    pub fn proc(&self) -> ProcId {
        self.proc
    }

    /// The process-session epoch.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    /// The stored template name.
    pub fn template(&self) -> &TemplateName {
        &self.template
    }

    /// The OS pid.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The current PTY size.
    pub fn size(&self) -> Size {
        self.size
    }

    /// The exit status once the process ended.
    pub fn exit(&self) -> Option<ExitStatus> {
        self.exit
    }

    /// The process reference pair.
    pub fn proc_ref(&self) -> ProcRef {
        ProcRef::new(self.proc, self.epoch)
    }
}

/// One journal record of a `Journals` reply (`0x15`, LP-21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalInfo {
    journal: JournalId,
    meta: Vec<u8>,
    start_off: Offset,
    end_off: Offset,
    start_seq: Seq,
    next_seq: Seq,
    processes: Vec<ProcessInfo>,
}

impl JournalInfo {
    /// Builds a journal record in canonical form: meta within its cap,
    /// at most [`PROC_SLOTS`] processes, strictly ascending by proc (LP-21).
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `META`, `END_OFF`, `NEXT_SEQ`, or
    /// `PROC_INFO` when a bound or ordering rule fails.
    pub fn try_new(
        journal: JournalId,
        meta: Vec<u8>,
        start_off: Offset,
        end_off: Offset,
        start_seq: Seq,
        next_seq: Seq,
        processes: Vec<ProcessInfo>,
    ) -> Result<Self, FrameError> {
        if meta.len() > PROC_MAX_META_BYTES {
            return Err(FrameError::BadValue(tag::META));
        }
        if start_off.raw() > end_off.raw() {
            return Err(FrameError::BadValue(tag::END_OFF));
        }
        if start_seq.raw() > next_seq.raw() {
            return Err(FrameError::BadValue(tag::NEXT_SEQ));
        }
        if processes.len() > PROC_SLOTS {
            return Err(FrameError::BadValue(tag::PROC_INFO));
        }
        if !processes
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.proc < b.proc))
        {
            return Err(FrameError::BadValue(tag::PROC_INFO));
        }
        Ok(Self {
            journal,
            meta,
            start_off,
            end_off,
            start_seq,
            next_seq,
            processes,
        })
    }

    /// The journal id.
    pub fn journal(&self) -> JournalId {
        self.journal
    }

    /// The opaque meta bytes.
    pub fn meta(&self) -> &[u8] {
        &self.meta
    }

    /// Oldest kept record start offset.
    pub fn start_off(&self) -> Offset {
        self.start_off
    }

    /// Exclusive end offset of stored records.
    pub fn end_off(&self) -> Offset {
        self.end_off
    }

    /// Sequence number of the oldest kept record or `next_seq` when empty.
    pub fn start_seq(&self) -> Seq {
        self.start_seq
    }

    /// Next sequence number to assign.
    pub fn next_seq(&self) -> Seq {
        self.next_seq
    }

    /// Process records sorted ascending by proc.
    pub fn processes(&self) -> &[ProcessInfo] {
        &self.processes
    }
}

/// `latticed-proc` to `latticed` reply and stream messages (LP-15 table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Answer to `Hello`.
    Hello {
        /// Protocol version, `1` in v1.
        version: u16,
        /// Feature bits, `0` in R9.
        features: u64,
    },
    /// Answer to `Open`.
    Opened {
        /// Created journal.
        journal: JournalId,
        /// Oldest kept offset, `0` on creation.
        start_off: Offset,
        /// Exclusive end offset, `0` on creation.
        end_off: Offset,
        /// Oldest kept seq, `0` on creation.
        start_seq: Seq,
        /// Next seq to assign, `0` on creation.
        next_seq: Seq,
    },
    /// Answer to `Spawn`.
    Spawned {
        /// Target journal.
        journal: JournalId,
        /// New process id.
        proc: ProcId,
        /// New process epoch.
        epoch: Epoch,
        /// OS pid.
        pid: u32,
        /// Template name echoed from the request.
        template: TemplateName,
    },
    /// Answer to `List`.
    Journals(Vec<JournalInfo>),
    /// One streamed journal entry or replay record.
    Entry {
        /// Source journal.
        journal: JournalId,
        /// Record start offset.
        offset: Offset,
        /// Record sequence number.
        seq: Seq,
        /// Source process id.
        proc: ProcId,
        /// Source process epoch.
        epoch: Epoch,
        /// Event payload.
        kind: EntryKind,
    },
    /// Stream gap before retained replay.
    Gap {
        /// Source journal.
        journal: JournalId,
        /// Oldest offset still kept.
        new_start: Offset,
    },
    /// Answer to `Trim`.
    Trimmed {
        /// Target journal.
        journal: JournalId,
        /// Oldest offset now kept.
        start_off: Offset,
    },
    /// Answer to `Drop`.
    Dropped {
        /// Removed journal.
        journal: JournalId,
    },
    /// Answer to `Close`.
    Closed {
        /// Closing journal.
        journal: JournalId,
    },
    /// Answer to `Wait`.
    Waited {
        /// Drained journal.
        journal: JournalId,
    },
    /// Answer to `Input`.
    InputAck {
        /// Target journal.
        journal: JournalId,
        /// Target process id.
        proc: ProcId,
        /// Target process epoch.
        epoch: Epoch,
    },
    /// Failure reply.
    Error {
        /// Wire error code.
        code: ErrorCode,
        /// Human-readable detail; never secrets or payload bytes.
        msg: String,
    },
}
