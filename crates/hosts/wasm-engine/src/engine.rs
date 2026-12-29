use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use lattice_wasm_runtime::World;
use wasmtime::Config;
use wasmtime::component::Component;

use crate::error::WasmEngineError;
use crate::host::{RunnerGrants, ViewerGrants};
use crate::inspect::validate_component;
use crate::inspect_v1_1::{AllowedImports, validate_component_v1_1};
use crate::inspect_v1_2::{AllowedImportsV1_2, validate_component_v1_2};
use crate::limits::{EPOCH_TICK_MS, EngineLimits};
use crate::runner::CompiledRunner;
use crate::runner_v1_1::CompiledRunnerV1_1;
use crate::runner_v1_2::CompiledRunnerV1_2;
use crate::viewer::CompiledViewer;
use crate::viewer_v1_1::CompiledViewerV1_1;
use crate::viewer_v1_2::CompiledViewerV1_2;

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
    pub(crate) fn new(engine: wasmtime::Engine) -> Arc<Self> {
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
        // Keep legacy 1.0-1.2 stores on the sync path. The async engine
        // configures concurrency separately.
        config.concurrency_support(false);
        // The v1 ABI is a single-memory component ABI. Rejecting the
        // multi-memory proposal at compile time keeps the per-memory byte
        // cap below from being multiplied by memories declared in one core
        // instance.
        config.wasm_multi_memory(false);
        config.cache(crate::cache::cache());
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

    /// Compiles and inspects a 1.1.0 runner component with explicit grants.
    ///
    /// Imports outside the granted capability set, WASI, or unknown runtime
    /// imports reject fail-closed at compile time (WA-2, WA-22, WR-19).
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_runner_v1_1(
        &self,
        bytes: &[u8],
        grants: RunnerGrants,
    ) -> Result<CompiledRunnerV1_1, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_1(
            &self.shared.engine,
            &component,
            AllowedImports::runner(grants),
        )?;
        Ok(CompiledRunnerV1_1::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
        ))
    }

    /// Compiles and inspects a 1.1.0 viewer component with explicit grants.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_viewer_v1_1(
        &self,
        bytes: &[u8],
        grants: ViewerGrants,
    ) -> Result<CompiledViewerV1_1, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_1(
            &self.shared.engine,
            &component,
            AllowedImports::viewer(grants),
        )?;
        Ok(CompiledViewerV1_1::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
        ))
    }

    /// Compiles and inspects a 1.2.0 runner component with explicit grants.
    ///
    /// Imports outside the granted `process-host` and `fs-host` set, WASI,
    /// or unknown runtime imports reject fail-closed at compile time.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_runner_v1_2(
        &self,
        bytes: &[u8],
        grants: RunnerGrants,
    ) -> Result<CompiledRunnerV1_2, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_2(
            &self.shared.engine,
            &component,
            AllowedImportsV1_2::runner(grants),
        )?;
        Ok(CompiledRunnerV1_2::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
        ))
    }

    /// Compiles and inspects a 1.2.0 viewer component with explicit grants.
    ///
    /// The 1.2.0 viewer world has no filesystem import; any `fs-host` import
    /// rejects fail-closed.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_viewer_v1_2(
        &self,
        bytes: &[u8],
        grants: ViewerGrants,
    ) -> Result<CompiledViewerV1_2, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_2(
            &self.shared.engine,
            &component,
            AllowedImportsV1_2::viewer(grants),
        )?;
        Ok(CompiledViewerV1_2::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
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
