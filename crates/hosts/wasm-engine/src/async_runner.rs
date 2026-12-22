//! Compiled and live 1.3.0 async runner components.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use lattice_wasm_runtime::{
    PackageVersion, ProcessEvent, RunnerCompletion, RunnerExport, RunnerInvocationOrder,
    RunnerStage, TimerGrant, TimerPort, validate_guest_error, validate_init_params_v1,
    validate_intent, validate_process_event, validate_query_call, validate_query_response,
    validate_state_bytes, validate_state_delta_bytes,
};
use wasmtime::Store;
use wasmtime::component::{Accessor, Component, HasSelf, Linker};

use crate::async_host::{AsyncFsHost, AsyncHostPorts, AsyncNetHost};
use crate::async_store::{AsyncHostState, new_async_store};
use crate::bindings::{runner_bindings_v1_3, runner_bindings_v1_4};
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::{ProcessHost, ProcessTransactionMode};
use crate::limits::EngineLimits;
use crate::store::{CallKind, arm_invocation, classify_instantiation_error};

mod tx;

type AccessorState<'a> = &'a Accessor<AsyncHostState, HasSelf<AsyncHostState>>;
type CallFuture<'a, R> = Pin<Box<dyn Future<Output = wasmtime::Result<R>> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AsyncRunnerVersion {
    V1_3,
    V1_4,
}

pub(crate) enum RunnerBindings {
    V1_3(runner_bindings_v1_3::Runner),
    V1_4(runner_bindings_v1_4::Runner),
}

/// Capability grants of one 1.3.0 or 1.4.0 async runner instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncRunnerGrants {
    process: bool,
    fs: bool,
    net: bool,
    timer: bool,
}

impl AsyncRunnerGrants {
    /// Grants no capability import.
    pub const fn none() -> Self {
        Self {
            process: false,
            fs: false,
            net: false,
            timer: false,
        }
    }

    /// Grants all 1.3.0/1.4.0 runner capability interfaces.
    pub const fn all() -> Self {
        Self {
            process: true,
            fs: true,
            net: true,
            timer: true,
        }
    }

    /// Grants only the async filesystem capability.
    pub const fn fs() -> Self {
        Self {
            process: false,
            fs: true,
            net: false,
            timer: false,
        }
    }

    /// Grants only the outbound network capability.
    pub const fn net() -> Self {
        Self {
            process: false,
            fs: false,
            net: true,
            timer: false,
        }
    }

    /// Grants only the 1.4.0 async timer capability.
    pub const fn timer() -> Self {
        Self {
            process: false,
            fs: false,
            net: false,
            timer: true,
        }
    }

    /// Returns these grants with `process-host` granted.
    pub const fn with_process(mut self) -> Self {
        self.process = true;
        self
    }

    /// Returns these grants with `fs-async-host` granted.
    pub const fn with_fs(mut self) -> Self {
        self.fs = true;
        self
    }

    /// Returns these grants with `net-host` granted.
    pub const fn with_net(mut self) -> Self {
        self.net = true;
        self
    }

    /// Returns these grants with `timer-host` granted (1.4.0+).
    pub const fn with_timer(mut self) -> Self {
        self.timer = true;
        self
    }

    /// Whether the process host interface is granted.
    pub const fn allows_process(self) -> bool {
        self.process
    }

    /// Whether the async filesystem interface is granted.
    pub const fn allows_fs(self) -> bool {
        self.fs
    }

    /// Whether the outbound network interface is granted.
    pub const fn allows_net(self) -> bool {
        self.net
    }

    /// Whether the async timer interface is granted (1.4.0+).
    pub const fn allows_timer(self) -> bool {
        self.timer
    }

    /// Derives runner grants from manifest facts under WR-68 and PERM-27.
    pub const fn from_manifest(
        api_major: u64,
        api_minor: u64,
        spawn_templates: usize,
        fs_resources: usize,
        net_resources: usize,
        built_in_trusted: bool,
    ) -> Self {
        Self::from_manifest_v1_4(
            api_major,
            api_minor,
            spawn_templates,
            fs_resources,
            net_resources,
            false,
            built_in_trusted,
        )
    }

    /// Derives 1.3.0/1.4.0 runner grants including the `timer` capability.
    pub const fn from_manifest_v1_4(
        api_major: u64,
        api_minor: u64,
        spawn_templates: usize,
        fs_resources: usize,
        net_resources: usize,
        has_timer: bool,
        built_in_trusted: bool,
    ) -> Self {
        let v1_3 = built_in_trusted && api_major == 1 && api_minor >= 3;
        let v1_4 = built_in_trusted && api_major == 1 && api_minor >= 4;
        Self {
            process: v1_3 && spawn_templates > 0,
            fs: v1_3 && fs_resources > 0,
            net: v1_3 && net_resources > 0,
            timer: v1_4 && has_timer,
        }
    }

    /// Derives grants from a [`PackageVersion`] and manifest facts.
    pub const fn from_version(
        api: PackageVersion,
        spawn_templates: usize,
        fs_resources: usize,
        net_resources: usize,
        built_in_trusted: bool,
    ) -> Self {
        Self::from_manifest(
            api.major(),
            api.minor(),
            spawn_templates,
            fs_resources,
            net_resources,
            built_in_trusted,
        )
    }
}

/// One compiled runner component validated against the 1.3.0 or 1.4.0 runner
/// world.
pub struct CompiledAsyncRunner {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
    grants: AsyncRunnerGrants,
    version: AsyncRunnerVersion,
}

impl std::fmt::Debug for CompiledAsyncRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledAsyncRunner(..)")
    }
}

impl CompiledAsyncRunner {
    pub(crate) fn new(
        shared: Arc<SharedEngine>,
        limits: EngineLimits,
        component: Component,
        grants: AsyncRunnerGrants,
        version: AsyncRunnerVersion,
    ) -> Self {
        Self {
            shared,
            limits,
            component,
            grants,
            version,
        }
    }

    /// The grants of this compiled artifact.
    pub const fn grants(&self) -> AsyncRunnerGrants {
        self.grants
    }

    /// Whether this artifact was compiled for the 1.4.0 runner world.
    pub const fn is_v1_4(&self) -> bool {
        matches!(self.version, AsyncRunnerVersion::V1_4)
    }

    /// Instantiates one 1.3.0 or 1.4.0 runner with explicit capability ports
    /// and no timer grant.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for start traps or resource exhaustion, or
    /// [`WasmEngineError::Engine`] for store or linker invariant failures.
    pub async fn instantiate<P, F, N>(
        &self,
        process: P,
        fs: F,
        net: N,
    ) -> Result<AsyncRunnerInstance, WasmEngineError>
    where
        P: ProcessHost + 'static,
        F: AsyncFsHost + 'static,
        N: AsyncNetHost + 'static,
    {
        self.instantiate_with_timer(process, fs, net, None, None)
            .await
    }

    /// Instantiates one 1.3.0 or 1.4.0 runner with explicit capability ports
    /// and an optional timer host/grant pair (1.4.0+).
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for start traps or resource exhaustion, or
    /// [`WasmEngineError::Engine`] for store or linker invariant failures.
    pub async fn instantiate_with_timer<P, F, N>(
        &self,
        process: P,
        fs: F,
        net: N,
        timer: Option<Arc<dyn TimerPort>>,
        timer_grant: Option<TimerGrant>,
    ) -> Result<AsyncRunnerInstance, WasmEngineError>
    where
        P: ProcessHost + 'static,
        F: AsyncFsHost + 'static,
        N: AsyncNetHost + 'static,
    {
        let mut linker = Linker::new(&self.shared.engine);
        let ports = AsyncHostPorts {
            process: Some(Box::new(process)),
            fs: Some(Arc::new(fs)),
            net: Some(Arc::new(net)),
            timer,
            timer_grant,
        };
        let mut store = new_async_store(&self.shared.engine, self.limits, ports)?;
        let bindings = self.instantiate_bindings(&mut linker, &mut store).await?;
        Ok(AsyncRunnerInstance {
            _shared: self.shared.clone(),
            store: Some(store),
            bindings,
            order: RunnerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }

    async fn instantiate_bindings(
        &self,
        linker: &mut Linker<AsyncHostState>,
        store: &mut Store<AsyncHostState>,
    ) -> Result<RunnerBindings, WasmEngineError> {
        match self.version {
            AsyncRunnerVersion::V1_3 => {
                runner_bindings_v1_3::Runner::add_to_linker::<
                    AsyncHostState,
                    HasSelf<AsyncHostState>,
                >(linker, |state| state)
                .map_err(|_| WasmEngineError::Engine)?;
                Ok(RunnerBindings::V1_3(
                    runner_bindings_v1_3::Runner::instantiate_async(store, &self.component, linker)
                        .await
                        .map_err(classify_instantiation_error)?,
                ))
            }
            AsyncRunnerVersion::V1_4 => {
                runner_bindings_v1_4::Runner::add_to_linker::<
                    AsyncHostState,
                    HasSelf<AsyncHostState>,
                >(linker, |state| state)
                .map_err(|_| WasmEngineError::Engine)?;
                Ok(RunnerBindings::V1_4(
                    runner_bindings_v1_4::Runner::instantiate_async(store, &self.component, linker)
                        .await
                        .map_err(classify_instantiation_error)?,
                ))
            }
        }
    }
}

/// One live 1.3.0 or 1.4.0 async runner component instance.
pub struct AsyncRunnerInstance {
    store: Option<Store<AsyncHostState>>,
    bindings: RunnerBindings,
    order: RunnerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for AsyncRunnerInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncRunnerInstance")
            .field("stage", &self.order.stage())
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

mod exports;
mod invoke;
