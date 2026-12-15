use lattice_proc_ipc::ErrorCode;

/// Why a process state operation failed. Each variant carries a stable
/// `proc.*` message and maps to the wire [`ErrorCode`] of LP-20.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// No journal with the requested id.
    #[error("proc.no_such_journal")]
    NoSuchJournal,
    /// `Open` named an existing journal.
    #[error("proc.journal_exists")]
    JournalExists,
    /// The journal is closing and refuses new spawns.
    #[error("proc.closing")]
    Closing,
    /// `Drop` found a live process or adopted session descendant.
    #[error("proc.busy")]
    Busy,
    /// No live process with this id and epoch.
    #[error("proc.no_such_proc")]
    NoSuchProc,
    /// The process epoch differs from the recorded epoch.
    #[error("proc.stale_epoch")]
    StaleEpoch,
    /// The process table already holds `PROC_SLOTS` records.
    #[error("proc.slots")]
    SpawnSlots,
    /// The process id is already recorded in the journal.
    #[error("proc.exists")]
    SpawnDuplicate,
    /// `Open` budget is outside the accepted range.
    #[error("proc.budget")]
    InvalidBudget,
    /// `Open` meta exceeds `PROC_MAX_META_BYTES`.
    #[error("proc.meta")]
    InvalidMeta,
    /// Spawn template name violates PR-41.
    #[error("proc.template")]
    InvalidTemplate,
    /// Spawn argv is empty or violates PR-41 bounds.
    #[error("proc.argv")]
    InvalidArgv,
    /// Spawn size is outside `Size` bounds.
    #[error("proc.size")]
    InvalidSize,
    /// Output chunk exceeds `PROC_OUTPUT_CHUNK_MAX_BYTES`.
    #[error("proc.output")]
    OutputTooLarge,
    /// A record does not fit the budget or offsets/sequences overflow.
    #[error("proc.record")]
    RecordTooLarge,
    /// Stored record bytes failed canonical decode.
    #[error("proc.corrupt")]
    Corrupt,
}

impl StateError {
    /// The stable message placed in `Error{code, msg}`.
    pub fn message(self) -> &'static str {
        match self {
            Self::NoSuchJournal => "proc.no_such_journal",
            Self::JournalExists => "proc.journal_exists",
            Self::Closing => "proc.closing",
            Self::Busy => "proc.busy",
            Self::NoSuchProc => "proc.no_such_proc",
            Self::StaleEpoch => "proc.stale_epoch",
            Self::SpawnSlots => "proc.slots",
            Self::SpawnDuplicate => "proc.exists",
            Self::InvalidBudget => "proc.budget",
            Self::InvalidMeta => "proc.meta",
            Self::InvalidTemplate => "proc.template",
            Self::InvalidArgv => "proc.argv",
            Self::InvalidSize => "proc.size",
            Self::OutputTooLarge => "proc.output",
            Self::RecordTooLarge => "proc.record",
            Self::Corrupt => "proc.corrupt",
        }
    }

    /// The stable log code; equal to [`StateError::message`].
    pub fn code(self) -> &'static str {
        self.message()
    }

    /// The wire error code of `Error{code, msg}` (LP-20).
    pub fn wire_code(self) -> ErrorCode {
        match self {
            Self::NoSuchJournal => ErrorCode::NoSuchJournal,
            Self::JournalExists => ErrorCode::JournalExists,
            Self::Closing => ErrorCode::Closing,
            Self::Busy => ErrorCode::Busy,
            Self::NoSuchProc => ErrorCode::NoSuchProc,
            Self::StaleEpoch => ErrorCode::StaleEpoch,
            Self::SpawnSlots | Self::SpawnDuplicate => ErrorCode::SpawnFailed,
            Self::InvalidBudget
            | Self::InvalidMeta
            | Self::InvalidTemplate
            | Self::InvalidArgv
            | Self::InvalidSize
            | Self::OutputTooLarge
            | Self::RecordTooLarge
            | Self::Corrupt => ErrorCode::Malformed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_and_wire_mapping_are_stable() {
        let cases = [
            (
                StateError::NoSuchJournal,
                "proc.no_such_journal",
                ErrorCode::NoSuchJournal,
            ),
            (
                StateError::JournalExists,
                "proc.journal_exists",
                ErrorCode::JournalExists,
            ),
            (StateError::Closing, "proc.closing", ErrorCode::Closing),
            (StateError::Busy, "proc.busy", ErrorCode::Busy),
            (
                StateError::NoSuchProc,
                "proc.no_such_proc",
                ErrorCode::NoSuchProc,
            ),
            (
                StateError::StaleEpoch,
                "proc.stale_epoch",
                ErrorCode::StaleEpoch,
            ),
            (StateError::SpawnSlots, "proc.slots", ErrorCode::SpawnFailed),
            (
                StateError::SpawnDuplicate,
                "proc.exists",
                ErrorCode::SpawnFailed,
            ),
            (
                StateError::InvalidBudget,
                "proc.budget",
                ErrorCode::Malformed,
            ),
            (StateError::InvalidMeta, "proc.meta", ErrorCode::Malformed),
            (
                StateError::InvalidTemplate,
                "proc.template",
                ErrorCode::Malformed,
            ),
            (StateError::InvalidArgv, "proc.argv", ErrorCode::Malformed),
            (StateError::InvalidSize, "proc.size", ErrorCode::Malformed),
            (
                StateError::OutputTooLarge,
                "proc.output",
                ErrorCode::Malformed,
            ),
            (
                StateError::RecordTooLarge,
                "proc.record",
                ErrorCode::Malformed,
            ),
            (StateError::Corrupt, "proc.corrupt", ErrorCode::Malformed),
        ];
        for (error, code, wire) in cases {
            assert_eq!(error.code(), code, "case={code}");
            assert_eq!(error.message(), code, "case={code}");
            assert_eq!(error.wire_code(), wire, "case={code}");
            assert_eq!(error.to_string(), code, "case={code}");
        }
    }
}
