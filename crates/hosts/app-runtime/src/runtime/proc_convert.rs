//! Process daemon snapshot conversions and fresh recovery source.

use std::path::PathBuf;

use lattice_app_host::{ProcessEntry, ProcessRecord, ProcessRecovery, ProcessRecoverySource};
use lattice_proc_host::{
    EntrySnapshotKind, ExitSnapshot, ProcEvent, ProcHostError, RecoverySnapshot, journal_from_iid,
};
use lattice_wasm_runtime::{
    ExitStatus, ProcExit, ProcOutput, ProcRef, ProcResize, ProcessEvent, Size,
};

use crate::error::RuntimeError;

/// Fresh daemon journal snapshot reader for live runner recovery.
pub(super) struct SocketRecoverySource {
    socket: PathBuf,
}

impl SocketRecoverySource {
    pub(super) fn new(socket: PathBuf) -> Self {
        Self { socket }
    }
}

impl ProcessRecoverySource for SocketRecoverySource {
    fn fresh_recovery(&mut self, iid: &str) -> Option<ProcessRecovery> {
        let journal = journal_from_iid(iid)?;
        let snapshot = lattice_proc_host::read_recovery_snapshot(&self.socket, journal).ok()??;
        host_recovery(&snapshot).ok()
    }
}

/// Converts one daemon-owned recovered snapshot into the host form.
pub(super) fn host_recovery(snapshot: &RecoverySnapshot) -> Result<ProcessRecovery, RuntimeError> {
    let processes = snapshot
        .processes()
        .iter()
        .map(|record| {
            ProcessRecord::try_new(
                record.proc(),
                record.epoch(),
                record.template().to_owned(),
                record.pid(),
                record.cols(),
                record.rows(),
                record.exit().map(exit_status),
            )
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| RuntimeError::Proc("proc_host.snapshot".to_owned()))?;
    let mut entries = Vec::with_capacity(snapshot.entries().len());
    for entry in snapshot.entries() {
        let event = entry_event(entry.proc(), entry.epoch(), entry.kind())
            .ok_or_else(|| RuntimeError::Proc("proc_host.snapshot".to_owned()))?;
        entries.push(
            ProcessEntry::try_new(entry.seq(), event)
                .map_err(|_| RuntimeError::Proc("proc_host.snapshot".to_owned()))?,
        );
    }
    ProcessRecovery::try_new(
        snapshot.start_off(),
        snapshot.end_off(),
        snapshot.start_seq(),
        snapshot.next_seq(),
        processes,
        entries,
        snapshot.gap(),
    )
    .map_err(|_| RuntimeError::Proc("proc_host.snapshot".to_owned()))
}

pub(super) fn proc_error(error: ProcHostError) -> RuntimeError {
    RuntimeError::Proc(format!("{}: {error}", error.code()))
}

/// Converts one live journal event into its instance id and process event.
pub(super) fn process_event(event: ProcEvent) -> Option<(String, ProcessEvent)> {
    match event {
        ProcEvent::Gap { iid, .. } => Some((iid, ProcessEvent::Gap)),
        ProcEvent::Entry {
            iid,
            proc,
            epoch,
            kind,
            ..
        } => Some((iid, entry_event(proc, epoch, &kind)?)),
    }
}

fn exit_status(snapshot: ExitSnapshot) -> ExitStatus {
    match snapshot {
        ExitSnapshot::Code(code) => ExitStatus::Code(code),
        ExitSnapshot::Signal(signal) => ExitStatus::Signal(signal),
    }
}

fn entry_event(proc: u64, epoch: u64, kind: &EntrySnapshotKind) -> Option<ProcessEvent> {
    let reference = ProcRef::try_new(proc, epoch).ok()?;
    match kind {
        EntrySnapshotKind::Output { bytes } => Some(ProcessEvent::Output(
            ProcOutput::try_new(reference, bytes.clone()).ok()?,
        )),
        EntrySnapshotKind::Exit { status } => Some(ProcessEvent::Exit(
            ProcExit::try_new(reference, exit_status(*status)).ok()?,
        )),
        EntrySnapshotKind::Resize { cols, rows } => {
            let size = Size::try_new(*cols, *rows).ok()?;
            Some(ProcessEvent::Resize(
                ProcResize::try_new(reference, size).ok()?,
            ))
        }
    }
}
