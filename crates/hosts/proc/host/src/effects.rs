//! Transaction call recording, reservation allocation, and live commit
//! execution against `latticed-proc`.

use lattice_proc_ipc::{Epoch, ProcId, ProcRef as IpcProcRef, Size as IpcSize};
use lattice_wasm_engine::ProcessTransactionMode;
use lattice_wasm_runtime::{
    MAX_INTENT_BYTES, PROC_INPUT_QUEUE_MAX_BYTES, PROC_INPUT_RESERVE_BYTES, PROC_SLOTS,
    ProcRef as WasmProcRef, ProcessError, Signal as WasmSignal, Size as WasmSize,
};

use crate::daemon::{DaemonProcessHost, Effect};

impl DaemonProcessHost {
    pub(crate) fn begin_tx(&mut self, mode: ProcessTransactionMode) {
        self.drain_input_progress();
        self.clear_tx();
        self.mode = Some(mode);
    }

    pub(crate) fn abort_tx(&mut self) {
        self.clear_tx();
    }

    pub(crate) fn clear_tx(&mut self) {
        self.pending.clear();
        self.tx_input.clear();
        self.mode = None;
        self.reserves_input = false;
        self.replay_index = 0;
        self.replay_failed = false;
    }

    pub(crate) fn drain_input_progress(&mut self) {
        let snapshot = self.input_progress.borrow_and_update().clone();
        for (proc, total) in snapshot.released {
            let applied = self.applied_released.entry(proc).or_insert(0);
            let delta = total.saturating_sub(*applied);
            if delta > 0 {
                *applied = total;
                if let Some(queued) = self.queued_input.get_mut(&proc) {
                    let released = usize::try_from(delta).unwrap_or(usize::MAX);
                    *queued = queued.saturating_sub(released);
                }
                if self.queued_input.get(&proc) == Some(&0) {
                    self.queued_input.remove(&proc);
                }
            }
        }
        for proc in snapshot.failed {
            self.input_failed.insert(proc);
            self.queued_input.remove(&proc);
        }
    }

    fn active_mode(&self) -> Result<ProcessTransactionMode, ProcessError> {
        self.mode.ok_or(ProcessError::ProcessGone)
    }

    pub(crate) fn call_spawn(
        &mut self,
        template_name: &str,
        size: WasmSize,
    ) -> Result<WasmProcRef, ProcessError> {
        self.drain_input_progress();
        let ipc_size = wasm_size(size)?;
        let template = self
            .config
            .templates()
            .iter()
            .find(|template| template.name() == template_name)
            .ok_or(ProcessError::UnknownTemplate)?;
        let expanded = template.expand(
            ipc_size,
            self.config.iid_text(),
            self.config.cwd(),
            self.config.shell(),
        )?;
        let mode = self.active_mode()?;
        if mode == ProcessTransactionMode::Replay {
            return self.replay_spawn(template_name);
        }
        let reservations = self.pending_spawn_count();
        if self.records.len().saturating_add(reservations) >= PROC_SLOTS {
            return Err(ProcessError::LimitReached);
        }
        let proc = self.allocate_proc().ok_or(ProcessError::SpawnFailed)?;
        let epoch = self.allocate_epoch().ok_or(ProcessError::SpawnFailed)?;
        let ipc_ref = IpcProcRef::try_new(proc, epoch).map_err(|_| ProcessError::SpawnFailed)?;
        let wasm_ref = WasmProcRef::try_new(proc, epoch).map_err(|_| ProcessError::SpawnFailed)?;
        self.pending.push(Effect::Spawn {
            proc_ref: ipc_ref,
            template: template.name().to_owned(),
            expanded,
        });
        Ok(wasm_ref)
    }

    fn replay_spawn(&mut self, template_name: &str) -> Result<WasmProcRef, ProcessError> {
        let Some(table) = self.config.recovery() else {
            self.replay_failed = true;
            return Err(ProcessError::SpawnFailed);
        };
        let Some(record) = table.records.get(self.replay_index) else {
            self.replay_failed = true;
            return Err(ProcessError::SpawnFailed);
        };
        if record.template() != template_name {
            self.replay_failed = true;
            return Err(ProcessError::SpawnFailed);
        }
        self.replay_index = self.replay_index.saturating_add(1);
        WasmProcRef::try_new(record.proc(), record.epoch()).map_err(|_| ProcessError::SpawnFailed)
    }

    pub(crate) fn call_write(
        &mut self,
        proc: WasmProcRef,
        bytes: &[u8],
    ) -> Result<(), ProcessError> {
        self.drain_input_progress();
        if bytes.len() > MAX_INTENT_BYTES {
            return Err(ProcessError::WriteTooLarge);
        }
        let target = wasm_proc_ref(proc)?;
        let mode = self.active_mode()?;
        if mode == ProcessTransactionMode::Replay {
            return Ok(());
        }
        self.validate_target(&target)?;
        let raw = target.proc().raw();
        let queued = self.queued_input.get(&raw).copied().unwrap_or(0);
        let pending = self.tx_input.get(&raw).copied().unwrap_or(0);
        let next = queued
            .checked_add(pending)
            .and_then(|total| total.checked_add(bytes.len()))
            .ok_or(ProcessError::InputFull)?;
        let reserve = if self.reserves_input {
            PROC_INPUT_RESERVE_BYTES
        } else {
            0
        };
        if next > PROC_INPUT_QUEUE_MAX_BYTES - reserve {
            return Err(ProcessError::InputFull);
        }
        let transaction = pending
            .checked_add(bytes.len())
            .ok_or(ProcessError::InputFull)?;
        self.tx_input.insert(raw, transaction);
        self.pending.push(Effect::Write {
            proc_ref: target,
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    pub(crate) fn call_resize(
        &mut self,
        proc: WasmProcRef,
        size: WasmSize,
    ) -> Result<(), ProcessError> {
        self.drain_input_progress();
        let target = wasm_proc_ref(proc)?;
        let size = wasm_size(size)?;
        let mode = self.active_mode()?;
        if mode == ProcessTransactionMode::Replay {
            return Ok(());
        }
        self.validate_target(&target)?;
        self.pending.push(Effect::Resize {
            proc_ref: target,
            size,
        });
        Ok(())
    }

    pub(crate) fn call_signal(
        &mut self,
        proc: WasmProcRef,
        signal: WasmSignal,
    ) -> Result<(), ProcessError> {
        self.drain_input_progress();
        let target = wasm_proc_ref(proc)?;
        let mode = self.active_mode()?;
        if mode == ProcessTransactionMode::Replay {
            return Ok(());
        }
        self.validate_target(&target)?;
        self.pending.push(Effect::Signal {
            proc_ref: target,
            signo: signal_signo(signal),
        });
        Ok(())
    }

    pub(crate) fn call_finish(&mut self) -> Result<(), ProcessError> {
        self.drain_input_progress();
        match self.active_mode()? {
            ProcessTransactionMode::Discard => Ok(()),
            ProcessTransactionMode::Live | ProcessTransactionMode::Replay => {
                self.pending.push(Effect::Finish);
                Ok(())
            }
        }
    }
    fn validate_target(&self, proc_ref: &IpcProcRef) -> Result<(), ProcessError> {
        let proc = proc_ref.proc().raw();
        let epoch = proc_ref.epoch().raw();
        if self.input_failed.contains(&proc) {
            return Err(ProcessError::ProcessGone);
        }
        if let Some(record) = self.records.iter().find(|record| record.proc() == proc) {
            if record.epoch() != epoch {
                return Err(ProcessError::StaleEpoch);
            }
            if record.exit().is_some() {
                return Err(ProcessError::ProcessGone);
            }
            return Ok(());
        }
        for effect in &self.pending {
            if let Effect::Spawn {
                proc_ref: reserved, ..
            } = effect
                && reserved.proc().raw() == proc
            {
                return if reserved.epoch().raw() == epoch {
                    Ok(())
                } else {
                    Err(ProcessError::StaleEpoch)
                };
            }
        }
        Err(ProcessError::UnknownProc)
    }

    fn pending_spawn_count(&self) -> usize {
        self.pending
            .iter()
            .filter(|effect| matches!(effect, Effect::Spawn { .. }))
            .count()
    }

    fn allocate_proc(&self) -> Option<u64> {
        let mut candidate = 1_u64;
        loop {
            if !self.proc_in_use(candidate) {
                return Some(candidate);
            }
            candidate = candidate.checked_add(1)?;
        }
    }

    fn proc_in_use(&self, proc: u64) -> bool {
        if self.records.iter().any(|record| record.proc() == proc) {
            return true;
        }
        self.pending.iter().any(|effect| {
            matches!(effect, Effect::Spawn { proc_ref, .. } if proc_ref.proc().raw() == proc)
        })
    }

    fn allocate_epoch(&self) -> Option<u64> {
        let mut max = 0_u64;
        for record in &self.records {
            max = max.max(record.epoch());
        }
        for effect in &self.pending {
            if let Effect::Spawn { proc_ref, .. } = effect {
                max = max.max(proc_ref.epoch().raw());
            }
        }
        max.checked_add(1)
    }
}

fn wasm_size(size: WasmSize) -> Result<IpcSize, ProcessError> {
    IpcSize::try_new(size.cols(), size.rows()).map_err(|_| ProcessError::SizeOutOfRange)
}

fn wasm_proc_ref(proc: WasmProcRef) -> Result<IpcProcRef, ProcessError> {
    if proc.proc() == 0 {
        return Err(ProcessError::UnknownProc);
    }
    if proc.epoch() == 0 {
        return Err(ProcessError::StaleEpoch);
    }
    let proc_id = ProcId::try_new(proc.proc()).map_err(|_| ProcessError::UnknownProc)?;
    let epoch = Epoch::try_new(proc.epoch()).map_err(|_| ProcessError::StaleEpoch)?;
    Ok(IpcProcRef::new(proc_id, epoch))
}

fn signal_signo(signal: WasmSignal) -> i32 {
    match signal {
        WasmSignal::Hup => 1,
        WasmSignal::Int => 2,
        WasmSignal::Term => 15,
        WasmSignal::Kill => 9,
        WasmSignal::Quit => 3,
        WasmSignal::Usr1 => 10,
        WasmSignal::Usr2 => 12,
        WasmSignal::Cont => 18,
        WasmSignal::Stop => 19,
    }
}
