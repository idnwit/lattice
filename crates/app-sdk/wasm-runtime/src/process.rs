//! Typed process capability boundary values and canonical `ProcessEvent`
//! encodings of PR-40, PR-41, and PR-51.

use serde::{Deserialize, Serialize};

use crate::bounds::{
    MAX_PROCESS_EVENT_BYTES, MAX_PTY_COLS, MAX_PTY_ROWS, PROC_OUTPUT_CHUNK_MAX_BYTES,
};
use crate::error::WasmRuntimeError;

/// Process reference record `{ proc, epoch }`; both values are nonzero.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProcRef {
    proc: u64,
    epoch: u64,
}

impl ProcRef {
    /// Creates a validated process reference.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidProcessRef`] when either field is zero.
    pub fn try_new(proc: u64, epoch: u64) -> Result<Self, WasmRuntimeError> {
        let value = Self { proc, epoch };
        value.validate()?;
        Ok(value)
    }

    /// The process identifier, at least 1.
    pub const fn proc(self) -> u64 {
        self.proc
    }

    /// The process-session epoch, at least 1.
    pub const fn epoch(self) -> u64 {
        self.epoch
    }

    /// Checks PR-40: both `proc` and `epoch` are nonzero.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidProcessRef`] when either field is zero.
    pub const fn validate(self) -> Result<(), WasmRuntimeError> {
        if self.proc == 0 {
            return Err(WasmRuntimeError::InvalidProcessRef { field: "proc" });
        }
        if self.epoch == 0 {
            return Err(WasmRuntimeError::InvalidProcessRef { field: "epoch" });
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) const fn unchecked(proc: u64, epoch: u64) -> Self {
        Self { proc, epoch }
    }
}

/// Process terminal size record `{ cols, rows }`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    /// Creates a validated terminal size.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::SizeOutOfRange`] when a dimension is zero or over
    /// its PR-40 bound.
    pub fn try_new(cols: u16, rows: u16) -> Result<Self, WasmRuntimeError> {
        let value = Self { cols, rows };
        value.validate()?;
        Ok(value)
    }

    /// Terminal columns.
    pub const fn cols(self) -> u16 {
        self.cols
    }

    /// Terminal rows.
    pub const fn rows(self) -> u16 {
        self.rows
    }

    /// Checks PR-40: `1..=MAX_PTY_COLS` and `1..=MAX_PTY_ROWS`.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::SizeOutOfRange`] when a dimension is zero or over
    /// its spec bound.
    pub const fn validate(self) -> Result<(), WasmRuntimeError> {
        if self.cols == 0 || self.cols > MAX_PTY_COLS || self.rows == 0 || self.rows > MAX_PTY_ROWS
        {
            return Err(WasmRuntimeError::SizeOutOfRange);
        }
        Ok(())
    }
}

/// Signal enum of PR-40; variant order matches canonical indices `0..=8`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Signal {
    /// `SIGHUP`.
    Hup,
    /// `SIGINT`.
    Int,
    /// `SIGTERM`.
    Term,
    /// `SIGKILL`.
    Kill,
    /// `SIGQUIT`.
    Quit,
    /// `SIGUSR1`.
    Usr1,
    /// `SIGUSR2`.
    Usr2,
    /// `SIGCONT`.
    Cont,
    /// `SIGSTOP`.
    Stop,
}

/// Process exit status variant of PR-40: `0 = code`, `1 = signal`.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExitStatus {
    /// Normal exit code.
    Code(i32),
    /// Terminating signal number.
    Signal(i32),
}

/// Process output event record of PR-40.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcOutput {
    proc: ProcRef,
    bytes: Vec<u8>,
}

impl ProcOutput {
    /// Creates a validated process output record.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidProcessRef`] or
    /// [`WasmRuntimeError::Bound`] for an over-bound output chunk.
    pub fn try_new(proc: ProcRef, bytes: Vec<u8>) -> Result<Self, WasmRuntimeError> {
        proc.validate()?;
        if bytes.len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
            return Err(WasmRuntimeError::Bound {
                what: "proc-output-chunk-bytes",
            });
        }
        Ok(Self { proc, bytes })
    }

    /// The owning process.
    pub const fn proc(&self) -> ProcRef {
        self.proc
    }

    /// The output bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Consumes the record and returns its output bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// Process exit event record of PR-40.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcExit {
    proc: ProcRef,
    status: ExitStatus,
}

impl ProcExit {
    /// Creates a validated process exit record.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidProcessRef`] when the process reference
    /// is zero.
    pub fn try_new(proc: ProcRef, status: ExitStatus) -> Result<Self, WasmRuntimeError> {
        proc.validate()?;
        Ok(Self { proc, status })
    }

    /// The owning process.
    pub const fn proc(self) -> ProcRef {
        self.proc
    }

    /// The exit status.
    pub const fn status(self) -> ExitStatus {
        self.status
    }
}

/// Process resize event record of PR-40.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcResize {
    proc: ProcRef,
    size: Size,
}

impl ProcResize {
    /// Creates a validated process resize record.
    ///
    /// # Errors
    ///
    /// [`WasmRuntimeError::InvalidProcessRef`] or
    /// [`WasmRuntimeError::SizeOutOfRange`].
    pub fn try_new(proc: ProcRef, size: Size) -> Result<Self, WasmRuntimeError> {
        proc.validate()?;
        size.validate()?;
        Ok(Self { proc, size })
    }

    /// The owning process.
    pub const fn proc(self) -> ProcRef {
        self.proc
    }

    /// The new terminal size.
    pub const fn size(self) -> Size {
        self.size
    }
}

/// Typed process event enum of PR-40 and WIT `proc-event`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessEvent {
    /// Output bytes for one process.
    Output(ProcOutput),
    /// Process exit.
    Exit(ProcExit),
    /// Process resize.
    Resize(ProcResize),
    /// Retained output gap marker.
    Gap,
}

/// Process error enum of PR-40; variant order matches canonical indices.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ProcessError {
    /// No process grant exists for the instance.
    NoGrant,
    /// Template name is not declared.
    UnknownTemplate,
    /// Template expansion violates bounds or reserved rules.
    InvalidTemplate,
    /// Proc id is absent.
    UnknownProc,
    /// Epoch differs from the current process record.
    StaleEpoch,
    /// Size is outside PR-40 bounds.
    SizeOutOfRange,
    /// Write bytes exceed `MAX_INTENT_BYTES`.
    WriteTooLarge,
    /// Pending input exceeds `PROC_INPUT_QUEUE_MAX_BYTES`.
    InputFull,
    /// Daemon spawn failed.
    SpawnFailed,
    /// Process slot table is full.
    LimitReached,
    /// Instance is closing or failed.
    Closing,
    /// Process exited or failed to become live.
    ProcessGone,
}

impl std::fmt::Display for ProcessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl ProcessError {
    /// Stable lowercase error token used by tests and logs.
    pub const fn as_str(self) -> &'static str {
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

/// Canonical postcard encoding of a process event (PR-40).
#[expect(
    clippy::expect_used,
    reason = "postcard serialization into an in-memory Vec is infallible for derived serde types: no IO, no custom serializer errors"
)]
pub fn encode_process_event(event: &ProcessEvent) -> Vec<u8> {
    postcard::to_allocvec(event).expect("serializing to a Vec is infallible")
}

/// Decodes and validates one canonical postcard process event.
///
/// Trailing bytes, non-minimal varints, malformed values, oversized output,
/// zero process references, invalid sizes, and encoded events over
/// `MAX_PROCESS_EVENT_BYTES` all reject.
///
/// # Errors
///
/// [`WasmRuntimeError::Decode`], [`WasmRuntimeError::InvalidProcessRef`],
/// [`WasmRuntimeError::SizeOutOfRange`], or [`WasmRuntimeError::Bound`].
pub fn decode_process_event(bytes: &[u8]) -> Result<ProcessEvent, WasmRuntimeError> {
    if bytes.len() > MAX_PROCESS_EVENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "process-event-bytes",
        });
    }
    let event: ProcessEvent = postcard::from_bytes(bytes).map_err(|_| WasmRuntimeError::Decode)?;
    if encode_process_event(&event) != bytes {
        return Err(WasmRuntimeError::Decode);
    }
    validate_process_event(&event)?;
    Ok(event)
}

/// Validates typed fields, output chunk, and encoded size of a process event.
///
/// # Errors
///
/// [`WasmRuntimeError::InvalidProcessRef`],
/// [`WasmRuntimeError::SizeOutOfRange`], or [`WasmRuntimeError::Bound`].
pub fn validate_process_event(event: &ProcessEvent) -> Result<(), WasmRuntimeError> {
    match event {
        ProcessEvent::Output(output) => {
            output.proc().validate()?;
            if output.bytes().len() > PROC_OUTPUT_CHUNK_MAX_BYTES {
                return Err(WasmRuntimeError::Bound {
                    what: "proc-output-chunk-bytes",
                });
            }
        }
        ProcessEvent::Exit(exit) => exit.proc().validate()?,
        ProcessEvent::Resize(resize) => {
            resize.proc().validate()?;
            resize.size().validate()?;
        }
        ProcessEvent::Gap => {}
    }
    let encoded = encode_process_event(event);
    if encoded.len() > MAX_PROCESS_EVENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "process-event-bytes",
        });
    }
    Ok(())
}

/// Validates process `write` bytes against `MAX_INTENT_BYTES` (PR-45).
///
/// # Errors
///
/// [`WasmRuntimeError::Bound`] with `what = "intent-bytes"` when over-bound.
pub fn validate_process_write(bytes: &[u8]) -> Result<(), WasmRuntimeError> {
    if bytes.len() > crate::bounds::MAX_INTENT_BYTES {
        return Err(WasmRuntimeError::Bound {
            what: "intent-bytes",
        });
    }
    Ok(())
}
