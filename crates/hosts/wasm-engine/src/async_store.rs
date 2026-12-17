//! Async runner per-instance store data and limits.

use std::sync::Arc;

use wasmtime::Store;
use wasmtime::component::ResourceTable;

use lattice_wasm_runtime::{MAX_OPEN_HANDLES, ProcessError, RunnerExport};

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
    pub(crate) table: ResourceTable,
    pub(crate) call_kind: CallKind,
    pub(crate) process_tx: Option<crate::host::ProcessTransactionMode>,
}

impl AsyncHostState {
    /// Whether the current export stage permits filesystem reads.
    pub(crate) fn fs_read_allowed(&self) -> bool {
        matches!(
            self.call_kind,
            CallKind::Runner(
                RunnerExport::Init
                    | RunnerExport::Load
                    | RunnerExport::Intent
                    | RunnerExport::ProcessEvent
                    | RunnerExport::Query
            )
        )
    }

    /// Whether the current export stage permits filesystem mutations.
    pub(crate) fn fs_write_allowed(&self) -> bool {
        matches!(
            self.call_kind,
            CallKind::Runner(
                RunnerExport::Init
                    | RunnerExport::Load
                    | RunnerExport::Intent
                    | RunnerExport::ProcessEvent
            )
        )
    }

    /// Whether the current export stage permits network calls.
    pub(crate) fn net_allowed(&self) -> bool {
        matches!(
            self.call_kind,
            CallKind::Runner(
                RunnerExport::Init
                    | RunnerExport::Load
                    | RunnerExport::Intent
                    | RunnerExport::ProcessEvent
            )
        )
    }

    /// Starts one host process transaction for the export about to run.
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
    let mut store = Store::new(
        engine,
        AsyncHostState {
            limits: InstanceResourceLimits::v1_3(limits.memory_bytes),
            process_host: ports.process,
            fs_host: ports.fs,
            net_host: ports.net,
            table,
            call_kind: CallKind::Idle,
            process_tx: None,
        },
    );
    store.limiter(|state| &mut state.limits);
    arm_invocation(&mut store, limits)?;
    Ok(store)
}
