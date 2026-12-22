//! The daemon-backed `ProcessHost` port implementation (PR-44, PR-48,
//! PR-64, PR-65, WH-56, WH-57).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::SyncSender;

use lattice_proc_client::ProcClient;
use lattice_wasm_engine::{ProcessHost, ProcessTransactionMode};
use lattice_wasm_runtime::{
    ProcRef as WasmProcRef, ProcessError, Signal as WasmSignal, Size as WasmSize,
};

use crate::error::ProcHostError;
use crate::hosting::ProcHostConfig;
use crate::input_writer::{InputChannel, InputProgress, WriterCommand, spawn_input_writer};
use crate::snapshot::ProcessSnapshot;

/// One recorded transaction effect executed only on a live commit.
#[derive(Clone, Debug)]
pub(crate) enum Effect {
    /// Spawn one process with its expanded template.
    Spawn {
        proc_ref: lattice_proc_ipc::ProcRef,
        template: String,
        expanded: crate::template::ExpandedSpawn,
    },
    /// Write input bytes to one PTY.
    Write {
        proc_ref: lattice_proc_ipc::ProcRef,
        bytes: Vec<u8>,
    },
    /// Resize one PTY.
    Resize {
        proc_ref: lattice_proc_ipc::ProcRef,
        size: lattice_proc_ipc::Size,
    },
    /// Signal one process group.
    Signal {
        proc_ref: lattice_proc_ipc::ProcRef,
        signo: i32,
    },
    /// Request instance finish after commit.
    Finish,
}

/// Process host adapter for one app instance journal.
pub struct DaemonProcessHost {
    pub(crate) config: ProcHostConfig,
    pub(crate) client: ProcClient,
    pub(crate) records: Vec<ProcessSnapshot>,
    pub(crate) journal_opened: bool,
    pub(crate) mode: Option<ProcessTransactionMode>,
    /// The active transaction is a `process-event` (PR-45).
    pub(crate) reserves_input: bool,
    pub(crate) pending: Vec<Effect>,
    pub(crate) queued_input: BTreeMap<u64, usize>,
    pub(crate) tx_input: BTreeMap<u64, usize>,
    pub(crate) input_commands: Option<SyncSender<WriterCommand>>,
    pub(crate) input_progress: tokio::sync::watch::Receiver<InputProgress>,
    pub(crate) applied_released: BTreeMap<u64, u64>,
    pub(crate) input_failed: BTreeSet<u64>,
    pub(crate) replay_index: usize,
    pub(crate) replay_failed: bool,
    pub(crate) finish_committed: bool,
}

impl DaemonProcessHost {
    /// Connects to the daemon socket and prepares an empty or replay table.
    ///
    /// # Errors
    ///
    /// [`ProcHostError::Client`] when the daemon connection or handshake fails.
    pub fn new(config: ProcHostConfig) -> Result<Self, ProcHostError> {
        let mut client = ProcClient::connect(config.socket()).map_err(ProcHostError::Client)?;
        let mut records = config
            .recovery()
            .map(|table| table.records.clone())
            .unwrap_or_default();
        let mut journal_opened = config.recovery().is_some();
        if !journal_opened {
            journal_opened = open_initial_journal(&mut client, &config, &mut records)?;
        }
        let input = spawn_input_writer(config.socket(), config.journal())?;
        let InputChannel { commands, progress } = input;
        Ok(Self {
            config,
            client,
            records,
            journal_opened,
            mode: None,
            reserves_input: false,
            pending: Vec::new(),
            queued_input: BTreeMap::new(),
            tx_input: BTreeMap::new(),
            input_commands: Some(commands),
            input_progress: progress,
            applied_released: BTreeMap::new(),
            input_failed: BTreeSet::new(),
            replay_index: 0,
            replay_failed: false,
            finish_committed: false,
        })
    }
}

fn open_initial_journal(
    client: &mut ProcClient,
    config: &ProcHostConfig,
    records: &mut Vec<ProcessSnapshot>,
) -> Result<bool, ProcHostError> {
    let budget =
        u64::try_from(lattice_wasm_runtime::PROC_OUTPUT_TAIL_MAX_BYTES).unwrap_or(u64::MAX);
    match client.open(config.journal(), config.iid_text().as_bytes(), budget) {
        Ok(_) => Ok(true),
        Err(lattice_proc_client::ClientError::Daemon {
            code: lattice_proc_ipc::ErrorCode::JournalExists,
            ..
        }) => {
            let list = client.list().map_err(ProcHostError::Client)?;
            let Some(info) = list
                .into_iter()
                .find(|info| info.journal() == config.journal())
            else {
                return Ok(true);
            };
            *records = info
                .processes()
                .iter()
                .map(ProcessSnapshot::from_info)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| ProcHostError::Snapshot)?;
            Ok(true)
        }
        Err(error) => Err(ProcHostError::Client(error)),
    }
}

impl ProcessHost for DaemonProcessHost {
    fn begin_transaction(&mut self, mode: ProcessTransactionMode) {
        self.begin_tx(mode);
    }

    fn reserve_input(&mut self) {
        self.reserves_input = true;
    }

    fn spawn(&mut self, template: &str, size: WasmSize) -> Result<WasmProcRef, ProcessError> {
        self.call_spawn(template, size)
    }

    fn write(&mut self, proc: WasmProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
        self.call_write(proc, bytes)
    }

    fn resize(&mut self, proc: WasmProcRef, size: WasmSize) -> Result<(), ProcessError> {
        self.call_resize(proc, size)
    }

    fn signal(&mut self, proc: WasmProcRef, signal: WasmSignal) -> Result<(), ProcessError> {
        self.call_signal(proc, signal)
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        self.call_finish()
    }

    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        self.drain_input_progress();
        self.commit_tx()
    }

    fn abort_transaction(&mut self) {
        self.abort_tx();
    }

    fn take_finish_committed(&mut self) -> bool {
        self.drain_input_progress();
        std::mem::take(&mut self.finish_committed)
    }
}
