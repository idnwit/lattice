//! Off-owner input transport: one writer thread owns per-process daemon
//! connections and ordered effect queues, sending at most one `Input` frame
//! per process while reporting acknowledgements and failures through a
//! bounded latest-value watch channel (PR-45, PR-46, PR-48, LP-35).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TryRecvError, sync_channel};
use std::thread;
use std::time::Duration;

use lattice_proc_client::ClientError;
use lattice_proc_ipc::{JournalId, ProcRef as IpcProcRef, Size};
use tokio::sync::watch;

use crate::error::ProcHostError;
use crate::input_proc::ProcWriter;

/// Bounded command queue size between the host and its writer thread.
const INPUT_COMMAND_QUEUE_LEN: usize = 32;

/// Poll slice while an ordered effect or input acknowledgement is pending.
pub(crate) const INPUT_POLL_SLICE: Duration = Duration::from_millis(2);

/// One ordered effect sent to the writer thread for one process.
pub(crate) enum WriterCommand {
    /// Queue input bytes for the process.
    Write {
        /// Target process reference.
        proc_ref: IpcProcRef,
        /// Bytes to write.
        bytes: Vec<u8>,
    },
    /// Resize the process PTY and report the daemon result.
    Resize {
        /// Target process reference.
        proc_ref: IpcProcRef,
        /// New PTY size.
        size: Size,
        /// Completion channel for the host commit.
        done: SyncSender<Result<(), ClientError>>,
    },
    /// Signal the process and report the daemon result.
    Signal {
        /// Target process reference.
        proc_ref: IpcProcRef,
        /// Signal number.
        signo: i32,
        /// Completion channel for the host commit.
        done: SyncSender<Result<(), ClientError>>,
    },
}

impl WriterCommand {
    pub(crate) fn proc_ref(&self) -> IpcProcRef {
        match self {
            Self::Write { proc_ref, .. }
            | Self::Resize { proc_ref, .. }
            | Self::Signal { proc_ref, .. } => *proc_ref,
        }
    }

    /// Fails an unsent ordered effect with the connect error.
    pub(crate) fn fail_with(self, error: ClientError) {
        match self {
            Self::Resize { done, .. } | Self::Signal { done, .. } => {
                let _sent = done.send(Err(error));
            }
            Self::Write { .. } => {}
        }
    }

    /// Fails a queued ordered effect whose host commit is waiting.
    pub(crate) fn fail(self) {
        match self {
            Self::Resize { done, .. } | Self::Signal { done, .. } => {
                let _sent = done.send(Err(ClientError::Closed));
            }
            Self::Write { .. } => {}
        }
    }
}

/// Latest cumulative input progress published by the writer thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct InputProgress {
    pub(crate) released: BTreeMap<u64, u64>,
    pub(crate) failed: BTreeSet<u64>,
}

/// Host-side handles to the input writer thread.
pub(crate) struct InputChannel {
    pub(crate) commands: SyncSender<WriterCommand>,
    pub(crate) progress: watch::Receiver<InputProgress>,
}

/// Spawns the per-host input writer thread for `socket`.
///
/// # Errors
///
/// The thread could not be spawned.
pub(crate) fn spawn_input_writer(
    socket: &Path,
    journal: JournalId,
) -> Result<InputChannel, ProcHostError> {
    let (commands, receiver) = sync_channel::<WriterCommand>(INPUT_COMMAND_QUEUE_LEN);
    let (progress_tx, progress_rx) = watch::channel(InputProgress::default());
    let path = socket.to_path_buf();
    thread::Builder::new()
        .name("lattice-proc-input".to_owned())
        .spawn(move || run_writer(&path, journal, &receiver, &progress_tx))
        .map_err(ProcHostError::Thread)?;
    Ok(InputChannel {
        commands,
        progress: progress_rx,
    })
}

fn run_writer(
    path: &Path,
    journal: JournalId,
    commands: &Receiver<WriterCommand>,
    progress_tx: &watch::Sender<InputProgress>,
) {
    let mut progress = InputProgress::default();
    let mut procs: BTreeMap<u64, ProcWriter> = BTreeMap::new();
    loop {
        let Some(batch) = drain_commands(commands) else {
            // Host dropped: exit even with an unacked in-flight Input.
            return;
        };
        for command in batch {
            ingest(path, command, &mut procs, &mut progress, progress_tx);
        }
        let pending = step_all(journal, &mut procs, &mut progress, progress_tx);
        let next = if pending {
            match commands.recv_timeout(INPUT_POLL_SLICE) {
                Ok(command) => Ok(command),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            commands.recv().map_err(|_| ())
        };
        match next {
            Ok(command) => ingest(path, command, &mut procs, &mut progress, progress_tx),
            Err(()) => return,
        }
    }
}

/// Drains ready commands; `None` when the host dropped its sender.
fn drain_commands(commands: &Receiver<WriterCommand>) -> Option<Vec<WriterCommand>> {
    let mut batch = Vec::new();
    loop {
        match commands.try_recv() {
            Ok(command) => batch.push(command),
            Err(TryRecvError::Empty) => return Some(batch),
            Err(TryRecvError::Disconnected) => return None,
        }
    }
}

fn ingest(
    path: &Path,
    command: WriterCommand,
    procs: &mut BTreeMap<u64, ProcWriter>,
    progress: &mut InputProgress,
    progress_tx: &watch::Sender<InputProgress>,
) {
    let raw = command.proc_ref().proc().raw();
    if progress.failed.contains(&raw) {
        command.fail();
        return;
    }
    if let Some(writer) = procs.get_mut(&raw) {
        writer.push(command);
        return;
    }
    match ProcWriter::connect(path, raw) {
        Ok(mut writer) => {
            writer.push(command);
            procs.insert(raw, writer);
        }
        Err(error) => {
            progress.failed.insert(raw);
            publish(progress_tx, progress);
            command.fail_with(error);
        }
    }
}

/// Steps every process writer; returns whether any work remains pending.
fn step_all(
    journal: JournalId,
    procs: &mut BTreeMap<u64, ProcWriter>,
    progress: &mut InputProgress,
    progress_tx: &watch::Sender<InputProgress>,
) -> bool {
    let mut failed = Vec::new();
    let mut pending = false;
    for (raw, writer) in procs.iter_mut() {
        let keep = writer.step(journal, progress, progress_tx);
        if keep {
            pending = pending || writer.has_pending();
        } else {
            failed.push(*raw);
        }
    }
    for raw in failed {
        let _removed = procs.remove(&raw);
    }
    pending
}

pub(crate) fn release(progress: &mut InputProgress, raw: u64, len: u64) {
    let entry = progress.released.entry(raw).or_insert(0);
    *entry = entry.saturating_add(len);
}

pub(crate) fn publish(tx: &watch::Sender<InputProgress>, progress: &InputProgress) {
    let _previous = tx.send_replace(progress.clone());
}
