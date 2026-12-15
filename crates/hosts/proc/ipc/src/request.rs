use crate::ids::{Epoch, JournalId, Offset, ProcId};
use crate::tags::tag;
use crate::types::{CloseMode, Size};
use lattice_proc_wire::FrameError;

/// `latticed` to `latticed-proc` request messages (LP-15 message table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// First message on a connection.
    Hello {
        /// Protocol version, `1` in v1.
        version: u16,
        /// Feature bits, `0` in R9 (LP-18).
        features: u64,
    },
    /// Create a journal for an instance `iid`.
    Open {
        /// New journal id.
        journal: JournalId,
        /// Opaque metadata, at most `PROC_MAX_META_BYTES`.
        meta: Vec<u8>,
        /// Kept-record byte budget, `PROC_MIN_JOURNAL_BUDGET..=PROC_JOURNAL_BUDGET_MAX`.
        budget: u64,
    },
    /// Start a process in the journal.
    Spawn(SpawnSpec),
    /// List every journal with its processes.
    List,
    /// Stream entries from `from_off` onward.
    Subscribe {
        /// Target journal.
        journal: JournalId,
        /// Requested start offset.
        from_off: Offset,
    },
    /// Stop streaming a journal; no reply.
    Unsubscribe {
        /// Target journal.
        journal: JournalId,
    },
    /// Drop records before `upto`.
    Trim {
        /// Target journal.
        journal: JournalId,
        /// Clamped first offset to keep.
        upto: Offset,
    },
    /// Write bytes to a live process PTY.
    Input {
        /// Target journal.
        journal: JournalId,
        /// Target process id.
        proc: ProcId,
        /// Target process epoch.
        epoch: Epoch,
        /// Bytes to write.
        bytes: Vec<u8>,
    },
    /// Resize a live process PTY; no reply on success.
    Resize {
        /// Target journal.
        journal: JournalId,
        /// Target process id.
        proc: ProcId,
        /// Target process epoch.
        epoch: Epoch,
        /// New PTY size.
        size: Size,
    },
    /// Send a signal to a live process; no reply on success.
    Signal {
        /// Target journal.
        journal: JournalId,
        /// Target process id.
        proc: ProcId,
        /// Target process epoch.
        epoch: Epoch,
        /// Linux signal number within `SIGNAL_MIN..=SIGNAL_MAX`.
        signo: i32,
    },
    /// Remove an idle journal.
    Drop {
        /// Target journal.
        journal: JournalId,
    },
    /// Mark a journal closing and signal its processes.
    Close {
        /// Target journal.
        journal: JournalId,
        /// Close or explicit kill mode.
        mode: CloseMode,
    },
    /// Wait until every process has exited and no descendant remains.
    Wait {
        /// Target journal.
        journal: JournalId,
    },
}

/// Fields of a `Spawn` request (`0x0003`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnSpec {
    journal: JournalId,
    template: String,
    argv: Vec<String>,
    env: Vec<String>,
    cwd: String,
    cols: u16,
    rows: u16,
    proc: ProcId,
    epoch: Epoch,
}

impl SpawnSpec {
    /// Builds a spawn request with structurally valid env entries.
    ///
    /// Env entries remain in wire order; duplicates are kept because later
    /// entries win (LP-32). Template, argv, and size bounds are checked by
    /// the state core when the process is recorded.
    ///
    /// # Errors
    ///
    /// [`FrameError::BadValue`] with tag `ENV` when an env entry has no `=`,
    /// an empty name, or contains NUL.
    #[expect(
        clippy::too_many_arguments,
        reason = "SpawnSpec mirrors the nine fixed fields of the v1 Spawn TLV table"
    )]
    pub fn try_new(
        journal: JournalId,
        template: String,
        argv: Vec<String>,
        env: Vec<String>,
        cwd: String,
        cols: u16,
        rows: u16,
        proc: ProcId,
        epoch: Epoch,
    ) -> Result<Self, FrameError> {
        for entry in &env {
            validate_env(entry)?;
        }
        Ok(Self {
            journal,
            template,
            argv,
            env,
            cwd,
            cols,
            rows,
            proc,
            epoch,
        })
    }

    /// Target journal.
    pub fn journal(&self) -> JournalId {
        self.journal
    }

    /// Template name bytes as sent.
    pub fn template(&self) -> &str {
        &self.template
    }

    /// Expanded argv entries in order.
    pub fn argv(&self) -> &[String] {
        &self.argv
    }

    /// `NAME=VALUE` entries in order.
    pub fn env(&self) -> &[String] {
        &self.env
    }

    /// Working directory bytes as sent.
    pub fn cwd(&self) -> &str {
        &self.cwd
    }

    /// Requested PTY columns.
    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// Requested PTY rows.
    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Reserved process id.
    pub fn proc(&self) -> ProcId {
        self.proc
    }

    /// Reserved process-session epoch.
    pub fn epoch(&self) -> Epoch {
        self.epoch
    }
}

fn validate_env(entry: &str) -> Result<(), FrameError> {
    let Some((name, _value)) = entry.split_once('=') else {
        return Err(FrameError::BadValue(tag::ENV));
    };
    if name.is_empty() || entry.as_bytes().contains(&0) {
        return Err(FrameError::BadValue(tag::ENV));
    }
    Ok(())
}
