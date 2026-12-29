//! Wasmtime engine configured for the 1.3.0 component-model async runner
//! world.

use std::sync::Arc;

use wasmtime::component::Component;
use wasmtime::{Config, Engine};

use crate::async_runner::{AsyncRunnerGrants, AsyncRunnerVersion, CompiledAsyncRunner};
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::ViewerGrants;
use crate::inspect_v1_3::{AllowedImportsV1_3, validate_component_v1_3};
use crate::inspect_v1_4::{AllowedImportsV1_4, validate_component_v1_4};
use crate::limits::EngineLimits;
use crate::viewer_v1_3::CompiledViewerV1_3;
use crate::viewer_v1_4::CompiledViewerV1_4;

/// One wasmtime engine for 1.3.0 async runner components.
///
/// Kept separate from [`crate::WasmEngine`] so legacy 1.0-1.2 stores retain
/// their frozen synchronous configuration (WR-74).
pub struct AsyncWasmEngine {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
}

impl AsyncWasmEngine {
    /// Creates one engine with component-model async, fuel metering, epoch
    /// interruption, and the same WR-23 resource maxima.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Engine`] when wasmtime rejects the configuration.
    pub fn new(limits: EngineLimits) -> Result<Self, WasmEngineError> {
        let limits = limits.clamped_to_spec_maxima();
        let mut config = Config::new();
        config.consume_fuel(true);
        config.epoch_interruption(true);
        config.wasm_multi_memory(false);
        config.concurrency_support(true);
        config.wasm_component_model_async(true);
        config.cache(crate::cache::cache());
        let engine = Engine::new(&config).map_err(|_| WasmEngineError::Engine)?;
        Ok(Self {
            shared: SharedEngine::new(engine),
            limits,
        })
    }

    /// The limits this engine enforces.
    pub const fn limits(&self) -> EngineLimits {
        self.limits
    }

    /// Compiles and inspects a 1.3.0 viewer component with explicit grants.
    ///
    /// The 1.3.0 package version requires the async-capable engine to compile
    /// its component type, while the viewer world keeps 1.2.0 sync exports
    /// and host interfaces (WA-36).
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_viewer_v1_3(
        &self,
        bytes: &[u8],
        grants: ViewerGrants,
    ) -> Result<CompiledViewerV1_3, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_3(
            &self.shared.engine,
            &component,
            AllowedImportsV1_3::viewer(grants),
        )?;
        Ok(CompiledViewerV1_3::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
        ))
    }

    /// Compiles and inspects a 1.3.0 runner component with explicit grants.
    ///
    /// Imports outside the granted 1.3.0 capability interfaces, WASI, or
    /// unknown runtime imports reject fail-closed at compile time.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_runner_v1_3(
        &self,
        bytes: &[u8],
        grants: AsyncRunnerGrants,
    ) -> Result<CompiledAsyncRunner, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_3(
            &self.shared.engine,
            &component,
            AllowedImportsV1_3::runner(grants),
        )?;
        Ok(CompiledAsyncRunner::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
            AsyncRunnerVersion::V1_3,
        ))
    }

    /// Compiles and inspects a 1.4.0 viewer component with explicit grants
    /// (WA-49, WA-56).
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_viewer_v1_4(
        &self,
        bytes: &[u8],
        grants: ViewerGrants,
    ) -> Result<CompiledViewerV1_4, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_4(
            &self.shared.engine,
            &component,
            AllowedImportsV1_4::viewer(grants),
        )?;
        Ok(CompiledViewerV1_4::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
        ))
    }

    /// Compiles and inspects a 1.4.0 runner component with explicit grants,
    /// including runner-only `timer-host@1.4.0` and required `tick` export
    /// (WA-47 through WA-55, WR-97).
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::MalformedComponent`],
    /// [`WasmEngineError::ForbiddenImport`], or
    /// [`WasmEngineError::WrongWorld`].
    pub fn compile_runner_v1_4(
        &self,
        bytes: &[u8],
        grants: AsyncRunnerGrants,
    ) -> Result<CompiledAsyncRunner, WasmEngineError> {
        let component = Component::new(&self.shared.engine, bytes)
            .map_err(|_| WasmEngineError::MalformedComponent)?;
        validate_component_v1_4(
            &self.shared.engine,
            &component,
            AllowedImportsV1_4::runner(grants),
        )?;
        Ok(CompiledAsyncRunner::new(
            self.shared.clone(),
            self.limits,
            component,
            grants,
            AsyncRunnerVersion::V1_4,
        ))
    }
}
