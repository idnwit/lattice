//! Replay process-table snapshot used by process transactions in replay
//! mode (WH-56, PR-55, PR-56).

use lattice_wasm_runtime::ProcessError;

use crate::snapshot::ProcessSnapshot;

/// Daemon process-table records and journal window for one replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayTable {
    pub(crate) records: Vec<ProcessSnapshot>,
}

impl ReplayTable {
    /// Validates the process table as strictly ascending by proc.
    ///
    /// # Errors
    ///
    /// [`ProcessError::InvalidTemplate`] when bounds are inverted, a proc is
    /// duplicated, or records are not ascending.
    pub fn new(
        records: Vec<ProcessSnapshot>,
        start_off: u64,
        end_off: u64,
        start_seq: u64,
        next_seq: u64,
        _gap: bool,
    ) -> Result<Self, ProcessError> {
        if start_off > end_off || start_seq > next_seq {
            return Err(ProcessError::InvalidTemplate);
        }
        if !records
            .windows(2)
            .all(|pair| matches!(pair, [a, b] if a.proc() < b.proc()))
        {
            return Err(ProcessError::InvalidTemplate);
        }
        Ok(Self { records })
    }
}
