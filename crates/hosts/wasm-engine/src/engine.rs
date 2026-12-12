use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use lattice_wasm_runtime::World;
use wasmtime::component::Component;
use wasmtime::{Config, ResourceLimiter, Store};

use crate::error::WasmEngineError;
use crate::inspect::validate_component;
use crate::limits::{EPOCH_TICK_MS, EngineLimits, epoch_deadline_ticks};
use crate::runner::CompiledRunner;
use crate::viewer::CompiledViewer;

/// Per-instance store data: the resource limiter wasmtime consults for
/// every allocation and growth.
pub(crate) struct HostState {
    pub(crate) limits: InstanceResourceLimits,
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
/// component object.
#[derive(Debug)]
pub(crate) struct InstanceResourceLimits {
    memory_bytes: usize,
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
        1
    }

    fn tables(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }
}

const MAX_TABLE_ELEMENTS: usize = 1024;

/// One wasmtime engine enforcing the v1 sandbox of WR-22 through WR-25.
///
/// The engine compiles and inspects components before any instantiation and
/// logically owns exactly one background epoch-ticker thread. The ticker
/// owns only an immutable engine clone and its stop channel end; it never
/// touches guest state. Instances are single-owner objects driven through
/// `&mut self`. Compiled artifacts and instances share the immutable engine
/// handle, so dropping this facade never disarms their time enforcement.
///
/// The engine is `Send` and `Sync` because wasmtime engines are, but the
/// type shares no mutable state across threads: compilation artifacts are
/// immutable after creation.
pub struct WasmEngine {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
}

/// Immutable engine state shared by the facade, compiled artifacts, and
/// live instances. The ticker does not own this Arc, so the last artifact
/// or instance drop also stops time enforcement cleanly.
pub(crate) struct SharedEngine {
    pub(crate) engine: wasmtime::Engine,
    _ticker: EpochTicker,
}

impl SharedEngine {
    fn new(engine: wasmtime::Engine) -> Arc<Self> {
        Arc::new(Self {
            _ticker: EpochTicker::start(engine.clone()),
            engine,
        })
    }
}

struct EpochTicker {
    stop: Option<SyncSender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl EpochTicker {
    fn start(engine: wasmtime::Engine) -> Self {
        let (stop_tx, stop_rx) = sync_channel::<()>(0);
        let thread = std::thread::spawn(move || tick_epoch(engine, stop_rx));
        Self {
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        // Dropping the sender disconnects the channel; the ticker exits
        // after at most one tick. Joining is synchronous and infallible
        // cleanup: a panicked ticker is already dead and nothing remains
        // to recover during shutdown.
        drop(self.stop.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            // The ticker thread panicked; the engine is dropping anyway.
        }
    }
}

impl WasmEngine {
    /// Creates one engine with fuel metering and epoch interruption enabled.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Engine`] when wasmtime rejects the configuration.
    pub fn new(limits: EngineLimits) -> Result<Self, WasmEngineError> {
        let limits = limits.clamped_to_spec_maxima();
        let mut config = Config::new();
        config.consume_fuel(true);
        config.epoch_interruption(true);
        // The v1 ABI is a single-memory component ABI. Rejecting the
        // multi-memory proposal at compile time keeps the per-memory byte
        // cap below from being multiplied by memories declared in one core
        // instance.
        config.wasm_multi_memory(false);
        let engine = wasmtime::Engine::new(&config).map_err(|_| WasmEngineError::Engine)?;
        Ok(Self {
            shared: SharedEngine::new(engine),
            limits,
        })
    }

    /// The limits this engine enforces.
    pub const fn limits(&self) -> EngineLimits {
        self.limits
    }

    /// Compiles and inspects runner component bytes.
    ///
    /// Compilation happens once per component; the returned artifact
    /// instantiates any number of independent runner instances. Inspection
    /// rejects every runtime import fail-closed and validates the exact
    /// required v1 export signatures of the runner world before instantiation.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_runner(&self, bytes: &[u8]) -> Result<CompiledRunner, WasmEngineError> {
        let component = self.compile(bytes, World::Runner)?;
        Ok(CompiledRunner::new(
            self.shared.clone(),
            self.limits,
            component,
        ))
    }

    /// Compiles and inspects viewer component bytes.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_viewer(&self, bytes: &[u8]) -> Result<CompiledViewer, WasmEngineError> {
        let component = self.compile(bytes, World::Viewer)?;
        Ok(CompiledViewer::new(
            self.shared.clone(),
            self.limits,
            component,
        ))
    }

    fn compile(&self, bytes: &[u8], world: World) -> Result<Component, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component(&self.shared.engine, &component, world)?;
        Ok(component)
    }
}

/// Continuously advances the engine epoch every tick until the stop channel
/// disconnects. Epoch interruption only traps guest code whose deadline
/// passed; idle engines pay one wakeup per tick.
fn tick_epoch(engine: wasmtime::Engine, stop: Receiver<()>) {
    while let Err(RecvTimeoutError::Timeout) =
        stop.recv_timeout(Duration::from_millis(EPOCH_TICK_MS))
    {
        engine.increment_epoch();
    }
}

/// Creates one instance store with the memory limiter active and fuel and
/// the epoch deadline armed, so even instantiation-time guest code is
/// bounded.
pub(crate) fn new_store(
    engine: &wasmtime::Engine,
    limits: EngineLimits,
) -> Result<Store<HostState>, WasmEngineError> {
    let mut store = Store::new(
        engine,
        HostState {
            limits: InstanceResourceLimits {
                memory_bytes: limits.memory_bytes,
            },
        },
    );
    store.limiter(|state| &mut state.limits);
    arm_invocation(&mut store, limits)?;
    Ok(store)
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
pub(crate) fn arm_invocation(
    store: &mut Store<HostState>,
    limits: EngineLimits,
) -> Result<(), WasmEngineError> {
    store
        .set_fuel(limits.call_fuel)
        .map_err(|_| WasmEngineError::Engine)?;
    store.set_epoch_deadline(epoch_deadline_ticks(limits.call_time_ms));
    Ok(())
}
