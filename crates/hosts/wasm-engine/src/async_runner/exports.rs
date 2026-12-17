//! Public export invocation methods of one live 1.3 async runner.

use super::invoke::convert_process_event;
use super::*;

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
}
