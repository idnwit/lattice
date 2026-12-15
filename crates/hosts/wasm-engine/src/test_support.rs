//! Test-support process host adapter for deterministic capability tests.

use std::sync::mpsc::SyncSender;

use lattice_wasm_runtime::{ProcRef, ProcessError, Signal, Size};

use crate::host::{ProcessHost, ProcessTransactionMode};

/// One recorded process host operation queued by [`RecordingProcessHost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedProcessOp {
    /// A spawn call with its reserved process reference.
    Spawn {
        /// Reserved process reference.
        proc: ProcRef,
        /// Requested manifest template.
        template: String,
        /// Requested terminal size.
        size: Size,
    },
    /// A write call.
    Write {
        /// Target process.
        proc: ProcRef,
        /// Input bytes.
        bytes: Vec<u8>,
    },
    /// A resize call.
    Resize {
        /// Target process.
        proc: ProcRef,
        /// New terminal size.
        size: Size,
    },
    /// A signal call.
    Signal {
        /// Target process.
        proc: ProcRef,
        /// Signal to deliver.
        signal: Signal,
    },
    /// A finish call.
    Finish,
}

/// One transaction boundary event emitted by [`RecordingProcessHost`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordedProcessEvent {
    /// Transaction began in the given mode.
    Begin(ProcessTransactionMode),
    /// Transaction committed with the applied operations.
    Commit(Vec<RecordedProcessOp>),
    /// Transaction aborted, discarding and releasing the recorded operations.
    Abort(Vec<RecordedProcessOp>),
}

/// Recording [`ProcessHost`] that honours transaction commit/abort semantics
/// and reports events on a bounded channel for tests.
pub struct RecordingProcessHost {
    tx: SyncSender<RecordedProcessEvent>,
    pending: Vec<RecordedProcessOp>,
    reserved: Vec<ProcRef>,
    live: Vec<ProcRef>,
}

impl RecordingProcessHost {
    /// Creates one recording host that emits events to `tx`.
    pub const fn new(tx: SyncSender<RecordedProcessEvent>) -> Self {
        Self {
            tx,
            pending: Vec::new(),
            reserved: Vec::new(),
            live: Vec::new(),
        }
    }

    fn send(&self, event: RecordedProcessEvent) {
        // The test receiver is drained; a closed receiver is also safe to ignore
        // because the host contract does not depend on observations.
        drop(self.tx.try_send(event));
    }
}

impl ProcessHost for RecordingProcessHost {
    fn begin_transaction(&mut self, mode: ProcessTransactionMode) {
        self.pending.clear();
        self.reserved.clear();
        self.send(RecordedProcessEvent::Begin(mode));
    }

    fn spawn(&mut self, template: &str, size: Size) -> Result<ProcRef, ProcessError> {
        let mut candidate = 7_u64;
        while self.reserved.iter().any(|proc| proc.proc() == candidate)
            || self.live.iter().any(|proc| proc.proc() == candidate)
        {
            candidate += 1;
        }
        let proc = ProcRef::try_new(candidate, 1).map_err(|_| ProcessError::SpawnFailed)?;
        self.reserved.push(proc);
        self.pending.push(RecordedProcessOp::Spawn {
            proc,
            template: template.to_owned(),
            size,
        });
        Ok(proc)
    }

    fn write(&mut self, proc: ProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
        self.pending.push(RecordedProcessOp::Write {
            proc,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    fn resize(&mut self, proc: ProcRef, size: Size) -> Result<(), ProcessError> {
        self.pending.push(RecordedProcessOp::Resize { proc, size });
        Ok(())
    }

    fn signal(&mut self, proc: ProcRef, signal: Signal) -> Result<(), ProcessError> {
        self.pending
            .push(RecordedProcessOp::Signal { proc, signal });
        Ok(())
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        self.pending.push(RecordedProcessOp::Finish);
        Ok(())
    }

    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        let applied = std::mem::take(&mut self.pending);
        self.send(RecordedProcessEvent::Commit(applied));
        self.live.append(&mut self.reserved);
        Ok(())
    }

    fn abort_transaction(&mut self) {
        let discarded = std::mem::take(&mut self.pending);
        self.reserved.clear();
        self.send(RecordedProcessEvent::Abort(discarded));
    }
}
