//! Live and replay commit execution against `latticed-proc` (PR-65,
//! PR-66, WH-56, WH-57).

use lattice_proc_client::ClientError;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use lattice_proc_ipc::{ErrorCode, ProcRef as IpcProcRef, Size as IpcSize, SpawnSpec};
use lattice_wasm_engine::ProcessTransactionMode;
use lattice_wasm_runtime::{PROC_OUTPUT_TAIL_MAX_BYTES, ProcessError};

use crate::daemon::{DaemonProcessHost, Effect};
use crate::input_writer::WriterCommand;
use crate::snapshot::ProcessSnapshot;

impl DaemonProcessHost {
    pub(crate) fn commit_tx(&mut self) -> Result<(), ProcessError> {
        let Some(mode) = self.mode.take() else {
            return Ok(());
        };
        let outcome = match mode {
            ProcessTransactionMode::Live => self.execute_live(),
            ProcessTransactionMode::Replay => self.execute_replay(),
            ProcessTransactionMode::Discard => Ok(false),
        };
        self.clear_tx();
        match outcome {
            Ok(finish) => {
                if finish {
                    self.finish_committed = true;
                }
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    fn execute_replay(&mut self) -> Result<bool, ProcessError> {
        let expected = self
            .config
            .recovery()
            .map(|table| table.records.len())
            .unwrap_or(0);
        if self.replay_failed || self.replay_index != expected {
            return Err(ProcessError::SpawnFailed);
        }
        let finish = self
            .pending
            .iter()
            .any(|effect| matches!(effect, Effect::Finish));
        Ok(finish)
    }

    fn execute_live(&mut self) -> Result<bool, ProcessError> {
        let effects = std::mem::take(&mut self.pending);
        let mut finish = false;
        for effect in effects {
            match effect {
                Effect::Spawn {
                    proc_ref,
                    template,
                    expanded,
                } => self.live_spawn(proc_ref, &template, expanded)?,
                Effect::Write { proc_ref, bytes } => self.live_write(proc_ref, &bytes)?,
                Effect::Resize { proc_ref, size } => self.live_resize(proc_ref, size)?,
                Effect::Signal { proc_ref, signo } => self.live_signal(proc_ref, signo)?,
                Effect::Finish => finish = true,
            }
        }
        Ok(finish)
    }

    fn live_spawn(
        &mut self,
        proc_ref: IpcProcRef,
        template: &str,
        expanded: crate::template::ExpandedSpawn,
    ) -> Result<(), ProcessError> {
        self.ensure_journal_open()?;
        let cols = expanded.size.cols();
        let rows = expanded.size.rows();
        let spec = SpawnSpec::try_new(
            self.config.journal(),
            template.to_owned(),
            expanded.argv,
            expanded.env,
            expanded.cwd,
            cols,
            rows,
            proc_ref.proc(),
            proc_ref.epoch(),
        )
        .map_err(|_| ProcessError::InvalidTemplate)?;
        let spawned = self.client.spawn(&spec).map_err(map_spawn_error)?;
        let record = ProcessSnapshot::try_new(
            proc_ref.proc().raw(),
            proc_ref.epoch().raw(),
            template.to_owned(),
            spawned.pid,
            cols,
            rows,
            None,
        )
        .map_err(|_| ProcessError::SpawnFailed)?;
        self.records.push(record);
        Ok(())
    }

    fn live_write(&mut self, proc_ref: IpcProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let command = WriterCommand::Write {
            proc_ref,
            bytes: bytes.to_vec(),
        };
        let sender = self
            .input_commands
            .as_ref()
            .ok_or(ProcessError::ProcessGone)?;
        sender
            .send(command)
            .map_err(|_| ProcessError::ProcessGone)?;
        let queued = self.queued_input.entry(proc_ref.proc().raw()).or_insert(0);
        *queued = queued.saturating_add(bytes.len());
        Ok(())
    }

    fn live_resize(&mut self, proc_ref: IpcProcRef, size: IpcSize) -> Result<(), ProcessError> {
        let (done, replies) = sync_channel(1);
        let sender = self
            .input_commands
            .as_ref()
            .ok_or(ProcessError::ProcessGone)?;
        sender
            .send(WriterCommand::Resize {
                proc_ref,
                size,
                done,
            })
            .map_err(|_| ProcessError::ProcessGone)?;
        wait_ordered(&replies)
    }

    fn live_signal(&mut self, proc_ref: IpcProcRef, signo: i32) -> Result<(), ProcessError> {
        let (done, replies) = sync_channel(1);
        let sender = self
            .input_commands
            .as_ref()
            .ok_or(ProcessError::ProcessGone)?;
        sender
            .send(WriterCommand::Signal {
                proc_ref,
                signo,
                done,
            })
            .map_err(|_| ProcessError::ProcessGone)?;
        wait_ordered(&replies)
    }

    fn ensure_journal_open(&mut self) -> Result<(), ProcessError> {
        if self.journal_opened {
            return Ok(());
        }
        let journal = self.config.journal();
        let meta = self.config.iid_text().as_bytes().to_vec();
        let budget = u64::try_from(PROC_OUTPUT_TAIL_MAX_BYTES).unwrap_or(u64::MAX);
        match self.client.open(journal, &meta, budget) {
            Ok(_) => {
                self.journal_opened = true;
                Ok(())
            }
            Err(ClientError::Daemon {
                code: ErrorCode::JournalExists,
                ..
            }) => {
                self.journal_opened = true;
                self.refresh_records(journal)
            }
            Err(error) => Err(map_spawn_error(error)),
        }
    }

    fn refresh_records(
        &mut self,
        journal: lattice_proc_ipc::JournalId,
    ) -> Result<(), ProcessError> {
        let list = self.client.list().map_err(map_spawn_error)?;
        let Some(info) = list.into_iter().find(|info| info.journal() == journal) else {
            return Err(ProcessError::Closing);
        };
        let mut records = Vec::with_capacity(info.processes().len());
        for process in info.processes() {
            records
                .push(ProcessSnapshot::from_info(process).map_err(|_| ProcessError::SpawnFailed)?);
        }
        self.records = records;
        Ok(())
    }
}

fn map_spawn_error(error: ClientError) -> ProcessError {
    match error {
        ClientError::Daemon { code, msg } => match code {
            ErrorCode::SpawnFailed if msg == "proc.slots" => ProcessError::LimitReached,
            ErrorCode::SpawnFailed => ProcessError::SpawnFailed,
            ErrorCode::StaleEpoch => ProcessError::StaleEpoch,
            ErrorCode::Closing | ErrorCode::NoSuchJournal => ProcessError::Closing,
            _ => ProcessError::SpawnFailed,
        },
        _ => ProcessError::SpawnFailed,
    }
}

fn wait_ordered(
    replies: &std::sync::mpsc::Receiver<Result<(), ClientError>>,
) -> Result<(), ProcessError> {
    match replies.recv_timeout(Duration::from_secs(31)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(map_proc_error(error)),
        Err(_) => Err(ProcessError::ProcessGone),
    }
}

fn map_proc_error(error: ClientError) -> ProcessError {
    match error {
        ClientError::Daemon { code, .. } => match code {
            ErrorCode::NoSuchProc => ProcessError::ProcessGone,
            ErrorCode::StaleEpoch => ProcessError::StaleEpoch,
            ErrorCode::Closing | ErrorCode::NoSuchJournal => ProcessError::Closing,
            _ => ProcessError::ProcessGone,
        },
        _ => ProcessError::ProcessGone,
    }
}
