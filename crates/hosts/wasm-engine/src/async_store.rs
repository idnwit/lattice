//! Async runner per-instance store data and limits.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use wasmtime::Store;
use wasmtime::component::ResourceTable;

use lattice_wasm_runtime::{ExportStage, MAX_OPEN_HANDLES, ProcessError, TimerGrant, TimerPort};

use crate::async_host::{AsyncFsHost, AsyncHostPorts, AsyncNetHost};
use crate::error::WasmEngineError;
use crate::host::ProcessHost;
use crate::limits::EngineLimits;
use crate::store::{CallKind, InstanceResourceLimits, arm_invocation};

/// Resource-table payload for one async runner instance plus capability
/// host ports and call context.
pub(crate) struct AsyncHostState {
    pub(crate) limits: InstanceResourceLimits,
    pub(crate) process_host: Option<Box<dyn ProcessHost>>,
    pub(crate) fs_host: Option<Arc<dyn AsyncFsHost>>,
    pub(crate) net_host: Option<Arc<dyn AsyncNetHost>>,
    pub(crate) timer_host: Option<Arc<dyn TimerPort>>,
    pub(crate) timer_grant: Option<TimerGrant>,
    pub(crate) sleep_done_tx: SyncSender<()>,
    pub(crate) sleep_done_rx: Receiver<()>,
    pub(crate) table: ResourceTable,
    pub(crate) call_kind: CallKind,
    pub(crate) process_tx: Option<crate::host::ProcessTransactionMode>,
}

impl AsyncHostState {
    /// Active [`ExportStage`] for capability gating (WR-76).
    pub(crate) fn export_stage(&self) -> ExportStage {
        match self.call_kind {
            CallKind::Runner(export) => ExportStage::from_runner_export(Some(export)),
            _ => ExportStage::Idle,
        }
    }

    /// Whether the current export stage permits filesystem reads.
    pub(crate) fn fs_read_allowed(&self) -> bool {
        self.export_stage().allows_fs_read()
    }

    /// Whether the current export stage permits filesystem mutations.
    pub(crate) fn fs_write_allowed(&self) -> bool {
        self.export_stage().allows_fs_write()
    }

    /// Whether the current export stage permits network calls.
    pub(crate) fn net_allowed(&self) -> bool {
        self.export_stage().allows_net()
    }

    /// Releases active sleep slots whose [`ActiveSleepGuard`] dropped since
    /// the last check (TIMER-11).
    pub(crate) fn drain_finished_sleeps(&mut self) {
        while self.sleep_done_rx.try_recv().is_ok() {
            if let Some(grant) = self.timer_grant.as_mut() {
                grant.finish_sleep();
            }
        }
    }

    /// Starts one host process transaction for the export about to run.
    /// PR-45: a `process-event` write stops short of the full input queue.
    pub(crate) fn reserve_process_input(&mut self) {
        if let Some(host) = self.process_host.as_mut() {
            host.reserve_input();
        }
    }

    pub(crate) fn begin_process_transaction(&mut self, mode: crate::host::ProcessTransactionMode) {
        if let Some(host) = self.process_host.as_mut() {
            host.begin_transaction(mode);
        }
        self.process_tx = Some(mode);
    }

    /// Commits the active process transaction after the host commit; discard
    /// transactions abort.
    pub(crate) fn commit_process_transaction(&mut self) -> Result<(), ProcessError> {
        let Some(mode) = self.process_tx.take() else {
            return Ok(());
        };
        let Some(host) = self.process_host.as_mut() else {
            return Ok(());
        };
        if mode == crate::host::ProcessTransactionMode::Discard {
            host.abort_transaction();
            Ok(())
        } else {
            host.commit_transaction()
        }
    }

    /// Aborts and rolls back the active process transaction, if any.
    pub(crate) fn abort_process_transaction(&mut self) {
        if self.process_tx.take().is_some()
            && let Some(host) = self.process_host.as_mut()
        {
            host.abort_transaction();
        }
    }

    pub(crate) fn has_process_transaction(
        &self,
        mode: crate::host::ProcessTransactionMode,
    ) -> bool {
        self.process_tx == Some(mode)
    }

    pub(crate) fn take_process_finish(&mut self) -> bool {
        self.process_host
            .as_mut()
            .is_some_and(|host| host.take_finish_committed())
    }
}

impl Drop for AsyncHostState {
    fn drop(&mut self) {
        if let Some(grant) = self.timer_grant.as_mut() {
            grant.revoke();
        }
        self.abort_process_transaction();
    }
}

impl std::fmt::Debug for AsyncHostState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncHostState")
            .field("call_kind", &self.call_kind)
            .finish_non_exhaustive()
    }
}

/// Builds one async runner store with 1.3.0 capability cardinalities.
///
/// # Errors
///
/// [`WasmEngineError::Engine`] when store fuel setup fails.
pub(crate) fn new_async_store(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
    ports: AsyncHostPorts,
) -> Result<Store<AsyncHostState>, WasmEngineError> {
    let mut table = ResourceTable::with_capacity(MAX_OPEN_HANDLES);
    table.set_max_capacity(MAX_OPEN_HANDLES);
    let cap = ports
        .timer_grant
        .as_ref()
        .map_or(1, |grant| {
            usize::try_from(grant.policy().max_active()).unwrap_or(16)
        })
        .max(1);
    let (sleep_done_tx, sleep_done_rx) = sync_channel(cap);
    let mut store = Store::new(
        engine,
        AsyncHostState {
            limits: InstanceResourceLimits::v1_3(limits.memory_bytes),
            process_host: ports.process,
            fs_host: ports.fs,
            net_host: ports.net,
            timer_host: ports.timer,
            timer_grant: ports.timer_grant,
            sleep_done_tx,
            sleep_done_rx,
            table,
            call_kind: CallKind::Idle,
            process_tx: None,
        },
    );
    store.limiter(|state| &mut state.limits);
    arm_invocation(&mut store, limits)?;
    Ok(store)
}
