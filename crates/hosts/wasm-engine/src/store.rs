//! Per-instance wasmtime store state, version-specific resource limits, and
//! host transaction bookkeeping.

use wasmtime::{ResourceLimiter, Store};

use lattice_wasm_runtime::{ProcessError, RunnerExport, ViewerExport};

use crate::error::WasmEngineError;
use crate::host::{FsReadHost, ProcessHost, ProcessTransactionMode, ViewerHost};
use crate::limits::EngineLimits;

/// One queued read-only app query of a 1.1.0 viewer (WH-67).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingQuery {
    pub(crate) method: String,
    pub(crate) payload: Vec<u8>,
}

/// Which export invocation is currently in flight on one instance store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CallKind {
    /// No guest export is running.
    #[default]
    Idle,
    /// One runner export is running.
    Runner(RunnerExport),
    /// One viewer export is running.
    Viewer(ViewerExport),
}

/// Host callback ports attached to one instance store.
pub(crate) struct HostPorts {
    pub(crate) process: Option<Box<dyn ProcessHost>>,
    pub(crate) viewer: Option<Box<dyn ViewerHost>>,
    pub(crate) fs: Option<Box<dyn FsReadHost>>,
}

impl HostPorts {
    pub(crate) const fn empty() -> Self {
        Self {
            process: None,
            viewer: None,
            fs: None,
        }
    }
}

/// Per-instance store data: resource limiter, capability host ports, and
/// the current call context and transaction state.
pub(crate) struct HostState {
    pub(crate) limits: InstanceResourceLimits,
    pub(crate) process_host: Option<Box<dyn ProcessHost>>,
    pub(crate) viewer_host: Option<Box<dyn ViewerHost>>,
    pub(crate) fs_host: Option<Box<dyn FsReadHost>>,
    pub(crate) call_kind: CallKind,
    pub(crate) pending_query: Option<PendingQuery>,
    pub(crate) snapshot_failed: bool,
    pub(crate) process_tx: Option<ProcessTransactionMode>,
}

impl HostState {
    /// Starts one host process transaction for the guest export about to run.
    /// PR-45: a `process-event` write stops short of the full input queue.
    pub(crate) fn reserve_process_input(&mut self) {
        if let Some(host) = self.process_host.as_mut() {
            host.reserve_input();
        }
    }

    pub(crate) fn begin_process_transaction(&mut self, mode: ProcessTransactionMode) {
        if let Some(host) = self.process_host.as_mut() {
            host.begin_transaction(mode);
        }
        self.process_tx = Some(mode);
    }

    /// Commits the active process transaction after the host's transaction
    /// commit; discard transactions are always aborted.
    ///
    /// # Errors
    ///
    /// The [`ProcessError`] returned by the host port's commit.
    pub(crate) fn commit_process_transaction(&mut self) -> Result<(), ProcessError> {
        let Some(mode) = self.process_tx.take() else {
            return Ok(());
        };
        let Some(host) = self.process_host.as_mut() else {
            return Ok(());
        };
        if mode == ProcessTransactionMode::Discard {
            host.abort_transaction();
            Ok(())
        } else {
            host.commit_transaction()
        }
    }

    /// Aborts and rolls back the active process transaction, if one exists.
    pub(crate) fn abort_process_transaction(&mut self) {
        if self.process_tx.take().is_some()
            && let Some(host) = self.process_host.as_mut()
        {
            host.abort_transaction();
        }
    }

    /// Whether a process transaction is active in `mode`.
    pub(crate) fn has_process_transaction(&self, mode: ProcessTransactionMode) -> bool {
        self.process_tx == Some(mode)
    }

    /// Whether any process transaction is active.
    pub(crate) fn process_transaction_active(&self) -> bool {
        self.process_tx.is_some()
    }

    /// Consumes a committed `process.finish` marker from the process port.
    pub(crate) fn take_process_finish(&mut self) -> bool {
        self.process_host
            .as_mut()
            .is_some_and(|host| host.take_finish_committed())
    }

    /// Consumes the settings-snapshot failure marker.
    pub(crate) fn take_snapshot_failed(&mut self) -> bool {
        std::mem::take(&mut self.snapshot_failed)
    }
}

/// Resource limiter for the adapter policy of one top-level component
/// instance in a store.
///
/// Wasmtime's `StoreLimits::memory_size` is documented as a per-memory cap:
/// with several memories it can be multiplied. This limiter therefore allows
/// exactly one memory in the whole store, making the byte cap exact in the
/// aggregate as well. The instance/table/memory cardinality callbacks are
/// store-wide, so they aggregate over nested core instances inside that one
/// component instance. `instances` counts core instances, not the top-level
/// component object. Version 1.0.0 keeps one core instance and one table
/// (Wasmtime's single core module); 1.1.0 capability imports need extra
/// adapter core instances and tables, each still bounded.
#[derive(Debug)]
pub(crate) struct InstanceResourceLimits {
    memory_bytes: usize,
    core_instances: usize,
    tables: usize,
}

impl InstanceResourceLimits {
    const fn v1(memory_bytes: usize) -> Self {
        Self {
            memory_bytes,
            core_instances: V1_CORE_INSTANCES,
            tables: V1_TABLES,
        }
    }

    const fn v1_1(memory_bytes: usize) -> Self {
        Self {
            memory_bytes,
            core_instances: V1_1_CORE_INSTANCES,
            tables: V1_1_TABLES,
        }
    }

    const fn v1_2(memory_bytes: usize) -> Self {
        Self {
            memory_bytes,
            core_instances: V1_2_CORE_INSTANCES,
            tables: V1_2_TABLES,
        }
    }

    pub(crate) const fn v1_3(memory_bytes: usize) -> Self {
        Self {
            memory_bytes,
            core_instances: V1_3_CORE_INSTANCES,
            tables: V1_3_TABLES,
        }
    }
}

#[derive(Debug)]
struct ResourceLimitExceeded(&'static str);

impl std::fmt::Display for ResourceLimitExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ResourceLimitExceeded {}

impl ResourceLimiter for InstanceResourceLimits {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > self.memory_bytes || maximum.is_some_and(|maximum| desired > maximum) {
            Err(ResourceLimitExceeded("guest memory limit exceeded").into())
        } else {
            Ok(true)
        }
    }

    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        Err(error)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE_ELEMENTS || maximum.is_some_and(|maximum| desired > maximum) {
            Err(ResourceLimitExceeded("guest table limit exceeded").into())
        } else {
            Ok(true)
        }
    }

    fn table_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        Err(error)
    }

    fn instances(&self) -> usize {
        self.core_instances
    }

    fn tables(&self) -> usize {
        self.tables
    }

    fn memories(&self) -> usize {
        1
    }
}

const MAX_TABLE_ELEMENTS: usize = 1024;
const V1_CORE_INSTANCES: usize = 1;
const V1_TABLES: usize = 1;
const V1_1_CORE_INSTANCES: usize = 4;
const V1_1_TABLES: usize = 8;
const V1_2_CORE_INSTANCES: usize = 8;
const V1_2_TABLES: usize = 16;
const V1_3_CORE_INSTANCES: usize = 24;
const V1_3_TABLES: usize = 48;

/// Creates one 1.0.0 instance store with frozen single-core/single-table
/// cardinalities.
///
/// # Errors
///
/// [`WasmEngineError::Engine`] when store fuel setup fails.
pub(crate) fn new_store(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
) -> Result<Store<HostState>, WasmEngineError> {
    build_store(
        engine,
        limits,
        InstanceResourceLimits::v1(limits.memory_bytes),
        HostPorts::empty(),
    )
}

/// Creates one 1.1.0 instance store with capability-import cardinalities.
///
/// # Errors
///
/// [`WasmEngineError::Engine`] when store fuel setup fails.
pub(crate) fn new_store_with(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
    ports: HostPorts,
) -> Result<Store<HostState>, WasmEngineError> {
    build_store(
        engine,
        limits,
        InstanceResourceLimits::v1_1(limits.memory_bytes),
        ports,
    )
}

/// Creates one 1.2.0 instance store with read-only FS import cardinalities.
///
/// # Errors
///
/// [`WasmEngineError::Engine`] when store fuel setup fails.
pub(crate) fn new_store_with_v1_2(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
    ports: HostPorts,
) -> Result<Store<HostState>, WasmEngineError> {
    build_store(
        engine,
        limits,
        InstanceResourceLimits::v1_2(limits.memory_bytes),
        ports,
    )
}

/// Creates one 1.3.0 instance store with async-world cardinalities.
///
/// # Errors
///
/// [`WasmEngineError::Engine`] when store fuel setup fails.
pub(crate) fn new_store_with_v1_3(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
    ports: HostPorts,
) -> Result<Store<HostState>, WasmEngineError> {
    build_store(
        engine,
        limits,
        InstanceResourceLimits::v1_3(limits.memory_bytes),
        ports,
    )
}

fn build_store(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
    resource_limits: InstanceResourceLimits,
    ports: HostPorts,
) -> Result<Store<HostState>, WasmEngineError> {
    let mut store = Store::new(
        engine,
        HostState {
            limits: resource_limits,
            process_host: ports.process,
            viewer_host: ports.viewer,
            fs_host: ports.fs,
            call_kind: CallKind::Idle,
            pending_query: None,
            snapshot_failed: false,
            process_tx: None,
        },
    );
    store.limiter(|state| &mut state.limits);
    arm_invocation(&mut store, limits)?;
    Ok(store)
}

/// Runs one guest invocation while recording the active export kind for host
/// import context checks, then resets the kind even on error or trap.
pub(crate) fn with_call_kind<R>(
    store: &mut Store<HostState>,
    kind: CallKind,
    f: impl FnOnce(&mut Store<HostState>) -> R,
) -> R {
    store.data_mut().call_kind = kind;
    let outcome = f(store);
    store.data_mut().call_kind = CallKind::Idle;
    outcome
}

/// Classifies instantiation after structural validation has already run.
///
/// At this point export-shape failures are adapter invariant violations, not
/// wrong-world evidence. Wasm traps and store resource-limit failures are
/// guest resource exhaustion (`Trap`); anything else is an engine or adapter
/// failure (`Engine`). Wasmtime 51 does not expose a typed error for the
/// store cardinality check, so the exact pinned engine message is recognized
/// for that one case.
pub(crate) fn classify_instantiation_error(error: wasmtime::Error) -> WasmEngineError {
    let is_resource_failure = error.chain().any(|cause| {
        if cause.downcast_ref::<wasmtime::Trap>().is_some()
            || cause.downcast_ref::<ResourceLimitExceeded>().is_some()
        {
            return true;
        }
        let message = cause.to_string();
        message
            .strip_prefix("resource limit exceeded: ")
            .is_some_and(|resource| {
                resource.starts_with("instance count too high")
                    || resource.starts_with("table count too high")
                    || resource.starts_with("memory count too high")
            })
    });
    if is_resource_failure {
        WasmEngineError::Trap
    } else {
        WasmEngineError::Engine
    }
}

/// Resets the deterministic fuel budget and the wall-clock backstop before
/// one export invocation (WR-23, WR-25).
pub(crate) fn arm_invocation<T>(
    store: &mut Store<T>,
    limits: EngineLimits,
) -> Result<(), WasmEngineError> {
    store
        .set_fuel(limits.call_fuel)
        .map_err(|_| WasmEngineError::Engine)?;
    store.set_epoch_deadline(crate::limits::epoch_deadline_ticks(limits.call_time_ms));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{InstanceResourceLimits, ResourceLimiter};

    #[test]
    fn v1_and_v1_1_resource_limiter_cardinalities_are_version_specific() {
        let v1 = InstanceResourceLimits::v1(1024);
        assert_eq!(v1.instances(), 1, "case=v1-instances");
        assert_eq!(v1.tables(), 1, "case=v1-tables");
        assert_eq!(v1.memories(), 1, "case=v1-memories");
        let v1_1 = InstanceResourceLimits::v1_1(1024);
        assert_eq!(v1_1.instances(), 4, "case=v1_1-instances");
        assert_eq!(v1_1.tables(), 8, "case=v1_1-tables");
        assert_eq!(v1_1.memories(), 1, "case=v1_1-memories");
        let v1_2 = InstanceResourceLimits::v1_2(1024);
        assert_eq!(v1_2.instances(), 8, "case=v1_2-instances");
        assert_eq!(v1_2.tables(), 16, "case=v1_2-tables");
        assert_eq!(v1_2.memories(), 1, "case=v1_2-memories");
        let v1_3 = InstanceResourceLimits::v1_3(1024);
        assert_eq!(v1_3.instances(), 24, "case=v1_3-instances");
        assert_eq!(v1_3.tables(), 48, "case=v1_3-tables");
        assert_eq!(v1_3.memories(), 1, "case=v1_3-memories");
    }
}
