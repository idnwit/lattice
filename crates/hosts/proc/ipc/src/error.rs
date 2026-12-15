use serde::{Deserialize, Serialize};

/// Wire error codes of `Error{code, msg}` replies (LP-20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    /// Unknown message type.
    Unsupported,
    /// Frame, field, or command argument could not be accepted.
    Malformed,
    /// No live process with that id and epoch.
    NoSuchProc,
    /// No journal with that id.
    NoSuchJournal,
    /// `Open` named a journal that already exists.
    JournalExists,
    /// `Drop` found a live process or adopted session descendant.
    Busy,
    /// Process spawn failed or the process table is full.
    SpawnFailed,
    /// The spawn epoch does not exceed every journal epoch.
    StaleEpoch,
    /// The journal is closing and refuses new processes.
    Closing,
}

impl ErrorCode {
    /// The wire value of this code.
    pub fn raw(self) -> u16 {
        match self {
            Self::Unsupported => 1,
            Self::Malformed => 2,
            Self::NoSuchProc => 3,
            Self::NoSuchJournal => 4,
            Self::JournalExists => 5,
            Self::Busy => 6,
            Self::SpawnFailed => 7,
            Self::StaleEpoch => 8,
            Self::Closing => 9,
        }
    }

    /// Reads a wire code.
    pub fn from_raw(raw: u16) -> Option<Self> {
        match raw {
            1 => Some(Self::Unsupported),
            2 => Some(Self::Malformed),
            3 => Some(Self::NoSuchProc),
            4 => Some(Self::NoSuchJournal),
            5 => Some(Self::JournalExists),
            6 => Some(Self::Busy),
            7 => Some(Self::SpawnFailed),
            8 => Some(Self::StaleEpoch),
            9 => Some(Self::Closing),
            _ => None,
        }
    }

    /// Stable code name of LP-20.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Malformed => "malformed",
            Self::NoSuchProc => "no_such_proc",
            Self::NoSuchJournal => "no_such_journal",
            Self::JournalExists => "journal_exists",
            Self::Busy => "busy",
            Self::SpawnFailed => "spawn_failed",
            Self::StaleEpoch => "stale_epoch",
            Self::Closing => "closing",
        }
    }
}

/// App-facing process conditions of PR-40, encoded in this variant order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessError {
    /// No process grant, viewer-only instance, or api 1.0.0.
    NoGrant,
    /// Template name is absent from the manifest.
    UnknownTemplate,
    /// Template expansion violates bounds, reserved env, argument, or cwd rules.
    InvalidTemplate,
    /// Process id is absent from the instance table.
    UnknownProc,
    /// Epoch differs from the current process record.
    StaleEpoch,
    /// Requested PTY size is outside bounds.
    SizeOutOfRange,
    /// Write payload exceeds `MAX_INTENT_BYTES`.
    WriteTooLarge,
    /// Pending input exceeds `PROC_INPUT_QUEUE_MAX_BYTES`.
    InputFull,
    /// Daemon spawn failed.
    SpawnFailed,
    /// Process table holds `PROC_SLOTS` processes.
    LimitReached,
    /// Instance is closing or failed.
    Closing,
    /// Process exited or failed to become live.
    ProcessGone,
}

impl ProcessError {
    /// Stable condition code of PR-49.
    pub fn code(self) -> &'static str {
        match self {
            Self::NoGrant => "no_grant",
            Self::UnknownTemplate => "unknown_template",
            Self::InvalidTemplate => "invalid_template",
            Self::UnknownProc => "unknown_proc",
            Self::StaleEpoch => "stale_epoch",
            Self::SizeOutOfRange => "size_out_of_range",
            Self::WriteTooLarge => "write_too_large",
            Self::InputFull => "input_full",
            Self::SpawnFailed => "spawn_failed",
            Self::LimitReached => "limit_reached",
            Self::Closing => "closing",
            Self::ProcessGone => "process_gone",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_codes_round_trip_their_wire_values() {
        let all = [
            (ErrorCode::Unsupported, 1, "unsupported"),
            (ErrorCode::Malformed, 2, "malformed"),
            (ErrorCode::NoSuchProc, 3, "no_such_proc"),
            (ErrorCode::NoSuchJournal, 4, "no_such_journal"),
            (ErrorCode::JournalExists, 5, "journal_exists"),
            (ErrorCode::Busy, 6, "busy"),
            (ErrorCode::SpawnFailed, 7, "spawn_failed"),
            (ErrorCode::StaleEpoch, 8, "stale_epoch"),
            (ErrorCode::Closing, 9, "closing"),
        ];
        for (code, raw, name) in all {
            assert_eq!(code.raw(), raw, "case={name}");
            assert_eq!(code.code(), name, "case={name}");
            assert_eq!(ErrorCode::from_raw(raw), Some(code), "case={name}");
        }
        assert_eq!(ErrorCode::from_raw(0), None);
        assert_eq!(ErrorCode::from_raw(10), None);
    }

    #[test]
    fn process_error_variant_order_is_normative() {
        let all = [
            (ProcessError::NoGrant, 0u8, "no_grant"),
            (ProcessError::UnknownTemplate, 1, "unknown_template"),
            (ProcessError::InvalidTemplate, 2, "invalid_template"),
            (ProcessError::UnknownProc, 3, "unknown_proc"),
            (ProcessError::StaleEpoch, 4, "stale_epoch"),
            (ProcessError::SizeOutOfRange, 5, "size_out_of_range"),
            (ProcessError::WriteTooLarge, 6, "write_too_large"),
            (ProcessError::InputFull, 7, "input_full"),
            (ProcessError::SpawnFailed, 8, "spawn_failed"),
            (ProcessError::LimitReached, 9, "limit_reached"),
            (ProcessError::Closing, 10, "closing"),
            (ProcessError::ProcessGone, 11, "process_gone"),
        ];
        for (error, raw, name) in all {
            let bytes = postcard::to_allocvec(&error).unwrap();
            assert_eq!(bytes, [raw], "case={name}");
            assert_eq!(error.code(), name, "case={name}");
        }
    }
}
