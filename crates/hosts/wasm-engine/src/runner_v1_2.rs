use std::sync::Arc;

use lattice_wasm_runtime::{
    ProcessEvent, RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage,
    validate_guest_error, validate_init_params_v1, validate_intent, validate_process_event,
    validate_query_call, validate_query_response, validate_state_bytes, validate_state_delta_bytes,
};
use wasmtime::Store;
use wasmtime::component::{Component, HasSelf, Linker};

mod tx;

use crate::bindings::runner_bindings_v1_2;
use crate::convert;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::host::{FsReadHost, ProcessHost, ProcessTransactionMode, RunnerGrants};
use crate::limits::EngineLimits;
use crate::store::{
    CallKind, HostPorts, HostState, arm_invocation, classify_instantiation_error,
    new_store_with_v1_2, with_call_kind,
};

/// One compiled runner component validated against the 1.2.0 runner world.
pub struct CompiledRunnerV1_2 {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
    grants: RunnerGrants,
}

impl std::fmt::Debug for CompiledRunnerV1_2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledRunnerV1_2(..)")
    }
}

impl CompiledRunnerV1_2 {
    pub(crate) fn new(
        shared: Arc<SharedEngine>,
        limits: EngineLimits,
        component: Component,
        grants: RunnerGrants,
    ) -> Self {
        Self {
            shared,
            limits,
            component,
            grants,
        }
    }

    /// The grants of this compiled artifact.
    pub const fn grants(&self) -> RunnerGrants {
        self.grants
    }

    /// Instantiates one 1.2.0 runner with its injected process and FS ports.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for start traps or resource exhaustion, or
    /// [`WasmEngineError::Engine`] for store or linker invariant failures.
    pub fn instantiate<P: ProcessHost + 'static, F: FsReadHost + 'static>(
        &self,
        process: P,
        fs: F,
    ) -> Result<RunnerInstanceV1_2, WasmEngineError> {
        let mut linker = Linker::new(&self.shared.engine);
        let ports = HostPorts {
            process: Some(Box::new(process)),
            viewer: None,
            fs: Some(Box::new(fs)),
        };
        let mut store = new_store_with_v1_2(&self.shared.engine, self.limits, ports)?;
        if self.grants.allows_process() || self.grants.allows_fs_read() {
            runner_bindings_v1_2::Runner::add_to_linker::<HostState, HasSelf<HostState>>(
                &mut linker,
                |state| state,
            )
            .map_err(|_| WasmEngineError::Engine)?;
        }
        let bindings =
            runner_bindings_v1_2::Runner::instantiate(&mut store, &self.component, &linker)
                .map_err(classify_instantiation_error)?;
        Ok(RunnerInstanceV1_2 {
            _shared: self.shared.clone(),
            store,
            bindings,
            order: RunnerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }
}

/// One live 1.2.0 runner component instance.
pub struct RunnerInstanceV1_2 {
    store: Store<HostState>,
    bindings: runner_bindings_v1_2::Runner,
    order: RunnerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for RunnerInstanceV1_2 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerInstanceV1_2")
            .field("stage", &self.order.stage())
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl RunnerInstanceV1_2 {
    /// Whether the instance is dead and refuses further calls.
    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// The current host-independent lifecycle stage of the order guard.
    pub const fn stage(&self) -> RunnerStage {
        self.order.stage()
    }

    /// Consumes whether the last committed process transaction requested
    /// instance finish (PR-50, WH-57).
    pub fn take_finish_committed(&mut self) -> bool {
        self.store.data_mut().take_process_finish()
    }

    /// Invokes 1.2.0 runner `init` with schema/ABI v1 zero parameters.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_init_params_v1(params)?;
        self.order.begin(RunnerExport::Init)?;
        self.arm()?;
        self.store
            .data_mut()
            .begin_process_transaction(ProcessTransactionMode::Live);
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::Init),
            |store| self.bindings.call_init(store, params),
        );
        self.complete_unit(RunnerExport::Init, result)
    }

    /// Starts journal replay mode with `init` (WH-58).
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn init_replay(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_init_params_v1(params)?;
        self.order.enable_replay()?;
        self.order.begin(RunnerExport::Init)?;
        self.arm()?;
        self.store
            .data_mut()
            .begin_process_transaction(ProcessTransactionMode::Replay);
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::Init),
            |store| self.bindings.call_init(store, params),
        );
        self.complete_unit(RunnerExport::Init, result)
    }

    /// Invokes 1.2.0 runner `load` with bounded committed state bytes.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_state_bytes(state)?;
        self.order.begin(RunnerExport::Load)?;
        self.arm()?;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::Load),
            |store| self.bindings.call_load(store, state),
        );
        self.complete_unit(RunnerExport::Load, result)
    }

    /// Invokes 1.2.0 runner `intent` with final action segment and payload.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_intent(method, payload)?;
        self.order.begin(RunnerExport::Intent)?;
        self.arm()?;
        self.store
            .data_mut()
            .begin_process_transaction(ProcessTransactionMode::Live);
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::Intent),
            |store| self.bindings.call_intent(store, method, payload),
        );
        self.complete_unit(RunnerExport::Intent, result)
    }

    /// Invokes 1.2.0 runner `state` and returns complete state bytes.
    ///
    /// # Errors
    ///
    /// Contract, trap, or invalid-encoding failure.
    pub fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        self.order.begin(RunnerExport::State)?;
        self.arm()?;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::State),
            |store| self.bindings.call_state(store),
        );
        match result {
            Err(_) => {
                self.store.data_mut().abort_process_transaction();
                Err(self.fail_dead(WasmEngineError::Trap))
            }
            Ok(bytes) => match validate_state_bytes(&bytes) {
                Ok(()) => {
                    self.finish(RunnerExport::State, RunnerCompletion::Success)?;
                    Ok(bytes)
                }
                Err(_) => {
                    self.store.data_mut().abort_process_transaction();
                    Err(self.fail_dead(WasmEngineError::InvalidEncoding))
                }
            },
        }
    }

    /// Invokes 1.2.0 runner `state-delta` after the post-transaction `state`.
    ///
    /// # Errors
    ///
    /// Contract, trap, or invalid-encoding failure.
    pub fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        self.order.begin(RunnerExport::StateDelta)?;
        self.arm()?;
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::StateDelta),
            |store| self.bindings.call_state_delta(store),
        );
        match result {
            Err(_) => {
                self.store.data_mut().abort_process_transaction();
                Err(self.fail_dead(WasmEngineError::Trap))
            }
            Ok(bytes) => {
                if validate_state_delta_bytes(&bytes).is_err() {
                    self.store.data_mut().abort_process_transaction();
                    return Err(self.fail_dead(WasmEngineError::InvalidEncoding));
                }
                self.finish(RunnerExport::StateDelta, RunnerCompletion::Success)?;
                Ok(bytes)
            }
        }
    }

    /// Invokes 1.2.0 runner `process-event` with a validated process event.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn process_event(&mut self, event: &ProcessEvent) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_process_event(event)?;
        let event = convert::process_event_v1_2(event);
        let replay =
            self.order.replay_enabled() && self.order.stage() == RunnerStage::StartExportSucceeded;
        self.order.begin(RunnerExport::ProcessEvent)?;
        self.arm()?;
        if !self.store.data().process_transaction_active() {
            let mode = if replay {
                ProcessTransactionMode::Replay
            } else {
                ProcessTransactionMode::Live
            };
            self.store.data_mut().begin_process_transaction(mode);
            self.store.data_mut().reserve_process_input();
        }
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::ProcessEvent),
            |store| self.bindings.call_process_event(store, &event),
        );
        self.complete_unit(RunnerExport::ProcessEvent, result)
    }

    /// Invokes 1.1.0 read-only runner `query` with final action segment.
    ///
    /// # Errors
    ///
    /// Contract, app-error, trap, or invalid-encoding failure.
    pub fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        validate_query_call(method, payload)?;
        self.order.begin(RunnerExport::Query)?;
        self.arm()?;
        self.store
            .data_mut()
            .begin_process_transaction(ProcessTransactionMode::Discard);
        let result = with_call_kind(
            &mut self.store,
            CallKind::Runner(RunnerExport::Query),
            |store| self.bindings.call_query(store, method, payload),
        );
        self.store.data_mut().abort_process_transaction();
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(Err(guest_error)) => match validate_guest_error(&guest_error) {
                Ok(()) => {
                    self.finish(RunnerExport::Query, RunnerCompletion::AppError)?;
                    Err(WasmEngineError::AppError(guest_error))
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
            Ok(Ok(bytes)) => match validate_query_response(&bytes) {
                Ok(()) => {
                    self.finish(RunnerExport::Query, RunnerCompletion::Success)?;
                    Ok(bytes)
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }

    fn check_alive(&self) -> Result<(), WasmEngineError> {
        if self.dead {
            Err(WasmEngineError::Dead)
        } else {
            Ok(())
        }
    }

    fn arm(&mut self) -> Result<(), WasmEngineError> {
        arm_invocation(&mut self.store, self.limits)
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
        error
    }

    fn complete_unit(
        &mut self,
        export: RunnerExport,
        result: Result<Result<(), String>, wasmtime::Error>,
    ) -> Result<(), WasmEngineError> {
        match result {
            Err(_) => {
                self.store.data_mut().abort_process_transaction();
                Err(self.fail_dead(WasmEngineError::Trap))
            }
            Ok(Ok(())) => {
                self.finish(export, RunnerCompletion::Success)?;
                Ok(())
            }
            Ok(Err(guest_error)) => {
                self.store.data_mut().abort_process_transaction();
                match validate_guest_error(&guest_error) {
                    Ok(()) => {
                        self.finish(export, RunnerCompletion::AppError)?;
                        Err(WasmEngineError::AppError(guest_error))
                    }
                    Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
                }
            }
        }
    }
}
