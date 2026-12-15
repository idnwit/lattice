//! 1.1.0 runner process capability types and host calls.

pub use crate::abi::v1_1::runner_v1_1::lattice::app::types::{
    ExitStatus, ProcError, ProcEvent, ProcExit, ProcOutput, ProcRef, ProcResize, Signal, Size,
};

use crate::abi::v1_1::runner_v1_1::lattice::app::process_host;

/// Process error alias named after the spec's `ProcessError`.
pub type ProcessError = ProcError;

/// Process event alias named after the spec's `ProcessEvent`.
pub type ProcessEvent = ProcEvent;

/// Requests `process.spawn` for a declared template and terminal size.
///
/// # Errors
///
/// The typed [`ProcessError`] returned by the host.
pub fn spawn(template: &str, size: Size) -> Result<ProcRef, ProcessError> {
    process_host::spawn(template, size)
}

/// Requests `process.write` with bounded input bytes.
///
/// # Errors
///
/// The typed [`ProcessError`] returned by the host.
pub fn write(proc: ProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
    process_host::write(proc, bytes)
}

/// Requests `process.resize` for a live process.
///
/// # Errors
///
/// The typed [`ProcessError`] returned by the host.
pub fn resize(proc: ProcRef, size: Size) -> Result<(), ProcessError> {
    process_host::resize(proc, size)
}

/// Requests `process.signal` for a live process.
///
/// # Errors
///
/// The typed [`ProcessError`] returned by the host.
pub fn signal(proc: ProcRef, signal: Signal) -> Result<(), ProcessError> {
    process_host::signal(proc, signal)
}

/// Requests `process.finish` for the runner's own instance.
///
/// # Errors
///
/// The typed [`ProcessError`] returned by the host.
pub fn finish() -> Result<(), ProcessError> {
    process_host::finish()
}

/// Postcard unsigned varint encoder used by effect payload helpers.
pub(crate) fn encode_varint(mut value: usize, out: &mut Vec<u8>) {
    while value >= 0x80 {
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Canonical postcard encoding of one string.
pub(crate) fn encode_string_payload(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 4);
    encode_varint(text.len(), &mut out);
    out.extend_from_slice(text.as_bytes());
    out
}

/// Canonical postcard encoding of a `{ title, body }` record.
pub(crate) fn encode_notify_payload(title: &str, body: &str) -> Vec<u8> {
    let mut out = encode_string_payload(title);
    encode_varint(body.len(), &mut out);
    out.extend_from_slice(body.as_bytes());
    out
}

impl PartialEq for ProcRef {
    fn eq(&self, other: &Self) -> bool {
        self.proc == other.proc && self.epoch == other.epoch
    }
}

impl Eq for ProcRef {}

impl PartialEq for Size {
    fn eq(&self, other: &Self) -> bool {
        self.cols == other.cols && self.rows == other.rows
    }
}

impl Eq for Size {}

impl PartialEq for ExitStatus {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Code(left), Self::Code(right)) | (Self::Signal(left), Self::Signal(right)) => {
                left == right
            }
            _ => false,
        }
    }
}

impl Eq for ExitStatus {}

impl PartialEq for ProcOutput {
    fn eq(&self, other: &Self) -> bool {
        self.proc == other.proc && self.bytes == other.bytes
    }
}

impl Eq for ProcOutput {}

impl PartialEq for ProcExit {
    fn eq(&self, other: &Self) -> bool {
        self.proc == other.proc && self.status == other.status
    }
}

impl Eq for ProcExit {}

impl PartialEq for ProcResize {
    fn eq(&self, other: &Self) -> bool {
        self.proc == other.proc && self.size == other.size
    }
}

impl Eq for ProcResize {}

impl PartialEq for ProcEvent {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Output(left), Self::Output(right)) => left == right,
            (Self::Exit(left), Self::Exit(right)) => left == right,
            (Self::Resize(left), Self::Resize(right)) => left == right,
            (Self::Gap, Self::Gap) => true,
            _ => false,
        }
    }
}

impl Eq for ProcEvent {}
