//! Compiled and live 1.3.0 async runner components.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use lattice_wasm_runtime::{
    PackageVersion, ProcessEvent, RunnerCompletion, RunnerExport, RunnerInvocationOrder,
    RunnerStage, validate_guest_error, validate_init_params_v1, validate_intent,
    validate_process_event, validate_query_call, validate_query_response, validate_state_bytes,
    validate_state_delta_bytes,
};
use wasmtime::Store;
use wasmtime::component::{Accessor, Component, HasSelf, Linker};

use crate::async_host::{AsyncFsHost, AsyncHostPorts, AsyncNetHost};
use crate::async_store::{AsyncHostState, new_async_store};
use crate::bindings::runner_bindings_v1_3;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::{ProcessHost, ProcessTransactionMode};
use crate::limits::EngineLimits;
use crate::store::{CallKind, arm_invocation, classify_instantiation_error};

mod tx;

type AccessorState<'a> = &'a Accessor<AsyncHostState, HasSelf<AsyncHostState>>;
type CallFuture<'a, R> = Pin<Box<dyn Future<Output = wasmtime::Result<R>> + Send + 'a>>;

/// Capability grants of one 1.3.0 async runner instance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AsyncRunnerGrants {
    process: bool,
    fs: bool,
    net: bool,
}

impl AsyncRunnerGrants {
    /// Grants no capability import.
    pub const fn none() -> Self {
        Self {
            process: false,
            fs: false,
            net: false,
        }
    }

    /// Grants all three 1.3.0 runner capability interfaces.
    pub const fn all() -> Self {
        Self {
            process: true,
            fs: true,
            net: true,
        }
    }

    /// Grants only the async filesystem capability.
    pub const fn fs() -> Self {
        Self {
            process: false,
            fs: true,
            net: false,
        }
    }

    /// Grants only the outbound network capability.
    pub const fn net() -> Self {
        Self {
            process: false,
            fs: false,
            net: true,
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

    /// Derives runner grants from manifest facts under WR-78.
    pub const fn from_manifest(
        api_major: u64,
        api_minor: u64,
        spawn_templates: usize,
        fs_resources: usize,
        net_resources: usize,
        built_in_trusted: bool,
    ) -> Self {
        let v1_3 = built_in_trusted && api_major == 1 && api_minor >= 3;
        Self {
            process: v1_3 && spawn_templates > 0,
            fs: v1_3 && fs_resources > 0,
            net: v1_3 && net_resources > 0,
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

/// One compiled runner component validated against the 1.3.0 runner world.
pub struct CompiledAsyncRunner {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
    grants: AsyncRunnerGrants,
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
    ) -> Self {
        Self {
            shared,
            limits,
            component,
            grants,
        }
    }

    /// The grants of this compiled artifact.
    pub const fn grants(&self) -> AsyncRunnerGrants {
        self.grants
    }

    /// Instantiates one 1.3.0 runner with explicit capability ports.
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
        let mut linker = Linker::new(&self.shared.engine);
        let ports = AsyncHostPorts {
            process: Some(Box::new(process)),
            fs: Some(Arc::new(fs)),
            net: Some(Arc::new(net)),
        };
        let mut store = new_async_store(&self.shared.engine, self.limits, ports)?;
        runner_bindings_v1_3::Runner::add_to_linker::<AsyncHostState, HasSelf<AsyncHostState>>(
            &mut linker,
            |state| state,
        )
        .map_err(|_| WasmEngineError::Engine)?;
        let bindings =
            runner_bindings_v1_3::Runner::instantiate_async(&mut store, &self.component, &linker)
                .await
                .map_err(classify_instantiation_error)?;
        Ok(AsyncRunnerInstance {
            _shared: self.shared.clone(),
            store: Some(store),
            bindings,
            order: RunnerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }
}

/// One live 1.3.0 async runner component instance.
pub struct AsyncRunnerInstance {
    store: Option<Store<AsyncHostState>>,
    bindings: runner_bindings_v1_3::Runner,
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

impl AsyncRunnerInstance {
    /// Whether the instance is dead and refuses further calls.
    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// The current host-independent lifecycle stage.
    pub const fn stage(&self) -> RunnerStage {
        self.order.stage()
    }

    /// Consumes whether the last committed process transaction requested
    /// instance finish.
    pub fn take_finish_committed(&mut self) -> bool {
        self.store
            .as_mut()
            .is_some_and(|store| store.data_mut().take_process_finish())
    }

    /// Invokes 1.3.0 `init` with zero schema/ABI v1 parameters.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_init_params_v1(params)?;
        self.order.begin(RunnerExport::Init)?;
        self.begin_process_transaction(ProcessTransactionMode::Live);
        let bytes = params.to_vec();
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::Init),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_init(accessor, bytes).await })
                },
            )
            .await;
        self.complete_unit(RunnerExport::Init, result)
    }

    /// Starts journal replay mode with `init`.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_init_params_v1(params)?;
        self.order.enable_replay()?;
        self.order.begin(RunnerExport::Init)?;
        self.begin_process_transaction(ProcessTransactionMode::Replay);
        let bytes = params.to_vec();
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::Init),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_init(accessor, bytes).await })
                },
            )
            .await;
        self.complete_unit(RunnerExport::Init, result)
    }

    /// Invokes 1.3.0 `load` with bounded committed state bytes.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_state_bytes(state)?;
        self.order.begin(RunnerExport::Load)?;
        let bytes = state.to_vec();
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::Load),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_load(accessor, bytes).await })
                },
            )
            .await;
        self.complete_unit(RunnerExport::Load, result)
    }

    /// Invokes 1.3.0 `intent` with the final action segment and payload.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_intent(method, payload)?;
        self.order.begin(RunnerExport::Intent)?;
        self.begin_process_transaction(ProcessTransactionMode::Live);
        let method = method.to_owned();
        let payload = payload.to_vec();
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::Intent),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_intent(accessor, method, payload).await })
                },
            )
            .await;
        self.complete_unit(RunnerExport::Intent, result)
    }

    /// Invokes 1.3.0 `state` and returns complete state bytes.
    ///
    /// # Errors
    ///
    /// Contract, trap, or invalid-encoding failure.
    pub async fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        self.order.begin(RunnerExport::State)?;
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::State),
                |bindings, accessor| Box::pin(async move { bindings.call_state(accessor).await }),
            )
            .await;
        match result {
            Err(error) => Err(error),
            Ok(bytes) => match validate_state_bytes(&bytes) {
                Ok(()) => {
                    self.finish(RunnerExport::State, RunnerCompletion::Success)?;
                    Ok(bytes)
                }
                Err(_) => {
                    self.abort_process_transaction();
                    Err(self.fail_dead(WasmEngineError::InvalidEncoding))
                }
            },
        }
    }

    /// Invokes 1.3.0 `state-delta` after the post-transaction `state`.
    ///
    /// # Errors
    ///
    /// Contract, trap, or invalid-encoding failure.
    pub async fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        self.order.begin(RunnerExport::StateDelta)?;
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::StateDelta),
                |bindings, accessor| {
                    Box::pin(async move { bindings.call_state_delta(accessor).await })
                },
            )
            .await;
        match result {
            Err(error) => Err(error),
            Ok(bytes) => {
                if validate_state_delta_bytes(&bytes).is_err() {
                    self.abort_process_transaction();
                    return Err(self.fail_dead(WasmEngineError::InvalidEncoding));
                }
                self.finish(RunnerExport::StateDelta, RunnerCompletion::Success)?;
                Ok(bytes)
            }
        }
    }

    /// Invokes 1.3.0 `process-event` with a validated process event.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn process_event(&mut self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_process_event(event)?;
        let event = convert_process_event(event);
        let replay =
            self.order.replay_enabled() && self.order.stage() == RunnerStage::StartExportSucceeded;
        self.order.begin(RunnerExport::ProcessEvent)?;
        if !self.process_transaction_active() {
            let mode = if replay {
                ProcessTransactionMode::Replay
            } else {
                ProcessTransactionMode::Live
            };
            self.begin_process_transaction(mode);
        }
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::ProcessEvent),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_process_event(accessor, event).await })
                },
            )
            .await;
        self.complete_unit(RunnerExport::ProcessEvent, result)
    }

    /// Invokes 1.3.0 read-only `query` with the final action segment.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub async fn query(
        &mut self,
        method: &str,
        payload: &[u8],
    ) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        validate_query_call(method, payload)?;
        self.order.begin(RunnerExport::Query)?;
        self.begin_process_transaction(ProcessTransactionMode::Discard);
        let method = method.to_owned();
        let payload = payload.to_vec();
        let result = self
            .invoke(
                CallKind::Runner(RunnerExport::Query),
                move |bindings, accessor| {
                    Box::pin(async move { bindings.call_query(accessor, method, payload).await })
                },
            )
            .await;
        self.abort_process_transaction();
        match result {
            Err(error) => Err(error),
            Ok(Err(guest_error)) => {
                match self.complete_guest_error(RunnerExport::Query, guest_error) {
                    Ok(()) => Err(WasmEngineError::Engine),
                    Err(error) => Err(error),
                }
            }
            Ok(Ok(bytes)) => match validate_query_response(&bytes) {
                Ok(()) => {
                    self.finish(RunnerExport::Query, RunnerCompletion::Success)?;
                    Ok(bytes)
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }

    async fn invoke<R: Send + 'static>(
        &mut self,
        kind: CallKind,
        call: impl for<'a> FnOnce(
            &'a runner_bindings_v1_3::Runner,
            AccessorState<'a>,
        ) -> CallFuture<'a, R>,
    ) -> Result<R, WasmEngineError> {
        let limits = self.limits;
        let timeout_ms = limits.call_time_ms.max(1);
        let Self {
            store, bindings, ..
        } = self;
        let Some(store) = store.as_mut() else {
            return Err(WasmEngineError::Dead);
        };
        arm_invocation(store, limits)?;
        store.data_mut().call_kind = kind;
        let outcome = {
            let bindings = &*bindings;
            let future = store.run_concurrent(async |accessor| call(bindings, accessor).await);
            tokio::time::timeout(Duration::from_millis(timeout_ms), future).await
        };
        match outcome {
            Ok(Ok(Ok(value))) => {
                if let Some(store) = self.store.as_mut() {
                    store.data_mut().call_kind = CallKind::Idle;
                }
                Ok(value)
            }
            Ok(Ok(Err(_))) | Ok(Err(_)) | Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
        }
    }

    fn check_alive(&self) -> Result<(), WasmEngineError> {
        if self.dead {
            Err(WasmEngineError::Dead)
        } else {
            Ok(())
        }
    }

    fn finish(
        &mut self,
        export: RunnerExport,
        completion: RunnerCompletion,
    ) -> Result<(), WasmEngineError> {
        self.order.finish(export, completion)?;
        Ok(())
    }

    fn fail_dead(&mut self, error: WasmEngineError) -> WasmEngineError {
        self.dead = true;
        self.order.mark_dead();
        if let Some(store) = self.store.as_mut() {
            store.data_mut().abort_process_transaction();
        }
        // Dropping the store cancels any pending guest/host async tasks.
        self.store.take();
        error
    }

    fn abort_process_transaction(&mut self) {
        if let Some(store) = self.store.as_mut() {
            store.data_mut().abort_process_transaction();
        }
    }

    fn begin_process_transaction(&mut self, mode: ProcessTransactionMode) {
        if let Some(store) = self.store.as_mut() {
            store.data_mut().begin_process_transaction(mode);
        }
    }

    fn process_transaction_active(&self) -> bool {
        self.store
            .as_ref()
            .is_some_and(|store| store.data().process_tx.is_some())
    }

    fn complete_unit(
        &mut self,
        export: RunnerExport,
        result: Result<Result<(), String>, WasmEngineError>,
    ) -> Result<(), WasmEngineError> {
        match result {
            Err(error) => Err(error),
            Ok(Ok(())) => {
                self.finish(export, RunnerCompletion::Success)?;
                Ok(())
            }
            Ok(Err(guest_error)) => self.complete_guest_error(export, guest_error),
        }
    }

    fn complete_guest_error(
        &mut self,
        export: RunnerExport,
        guest_error: String,
    ) -> Result<(), WasmEngineError> {
        self.abort_process_transaction();
        match validate_guest_error(&guest_error) {
            Ok(()) => {
                self.finish(export, RunnerCompletion::AppError)?;
                Err(WasmEngineError::AppError(guest_error))
            }
            Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
        }
    }
}

fn convert_process_event(
    event: &ProcessEvent,
) -> runner_bindings_v1_3::lattice::app::types::ProcEvent {
    use runner_bindings_v1_3::lattice::app::types as wit;
    match event {
        ProcessEvent::Output(output) => wit::ProcEvent::Output(wit::ProcOutput {
            proc: wit::ProcRef {
                proc: output.proc().proc(),
                epoch: output.proc().epoch(),
            },
            bytes: output.bytes().to_vec(),
        }),
        ProcessEvent::Exit(exit) => wit::ProcEvent::Exit(wit::ProcExit {
            proc: wit::ProcRef {
                proc: exit.proc().proc(),
                epoch: exit.proc().epoch(),
            },
            status: match exit.status() {
                lattice_wasm_runtime::ExitStatus::Code(code) => wit::ExitStatus::Code(code),
                lattice_wasm_runtime::ExitStatus::Signal(signal) => wit::ExitStatus::Signal(signal),
            },
        }),
        ProcessEvent::Resize(resize) => wit::ProcEvent::Resize(wit::ProcResize {
            proc: wit::ProcRef {
                proc: resize.proc().proc(),
                epoch: resize.proc().epoch(),
            },
            size: wit::Size {
                cols: resize.size().cols(),
                rows: resize.size().rows(),
            },
        }),
        ProcessEvent::Gap => wit::ProcEvent::Gap,
    }
}
