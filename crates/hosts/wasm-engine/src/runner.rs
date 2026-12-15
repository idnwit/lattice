use lattice_wasm_runtime::{
    RunnerCompletion, RunnerExport, RunnerInvocationOrder, RunnerStage, validate_guest_error,
    validate_init_params_v1, validate_intent, validate_state_bytes,
};
use std::sync::Arc;

use wasmtime::Store;
use wasmtime::component::{Component, Linker};

use crate::bindings::runner_bindings;
use crate::engine::SharedEngine;
use crate::error::WasmEngineError;
use crate::limits::EngineLimits;
use crate::store::{HostState, arm_invocation, classify_instantiation_error, new_store};

/// One compiled runner component validated against the v1 runner world.
///
/// Wrong-world protection is structural: this type exists only for bytes
/// that passed runner-world import and export inspection, and it
/// instantiates only runner instances.
pub struct CompiledRunner {
    shared: Arc<SharedEngine>,
    limits: EngineLimits,
    component: Component,
}

impl std::fmt::Debug for CompiledRunner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CompiledRunner(..)")
    }
}

impl CompiledRunner {
    pub(crate) fn new(
        shared: Arc<SharedEngine>,
        limits: EngineLimits,
        component: Component,
    ) -> Self {
        Self {
            shared,
            limits,
            component,
        }
    }

    /// Instantiates one runner component instance with an empty linker.
    ///
    /// v1 grants no capability imports (WR-20), so the linker stays empty.
    /// Exact export shapes were already validated before this artifact was
    /// created. Failures here are runtime instantiation failures, never
    /// wrong-world evidence: start traps and resource exhaustion map to
    /// `trap`, while engine or adapter invariant failures map to
    /// `wasm_engine.engine`.
    ///
    /// # Errors
    ///
    /// [`WasmEngineError::Trap`] for instantiation-time guest trap or
    /// resource exhaustion, or [`WasmEngineError::Engine`] for store setup,
    /// engine, or adapter invariant failure.
    pub fn instantiate(&self) -> Result<RunnerInstance, WasmEngineError> {
        let linker = Linker::new(&self.shared.engine);
        let mut store = new_store(&self.shared.engine, self.limits)?;
        let bindings = runner_bindings::Runner::instantiate(&mut store, &self.component, &linker)
            .map_err(classify_instantiation_error)?;
        Ok(RunnerInstance {
            _shared: self.shared.clone(),
            store,
            bindings,
            order: RunnerInvocationOrder::new(),
            limits: self.limits,
            dead: false,
        })
    }
}

/// One live runner component instance.
///
/// The instance is a single-owner object: every invocation takes `&mut
/// self`, which makes concurrent or re-entrant invocation impossible in
/// safe Rust. The sans-IO [`RunnerInvocationOrder`] guard enforces the
/// serialized lifecycle of WR-33, WR-41, WR-43, and WH-9, including the
/// host-driven transaction outcome hooks. A trap or a contract-violating
/// output marks the instance dead; a guest app-error never does.
pub struct RunnerInstance {
    store: Store<HostState>,
    bindings: runner_bindings::Runner,
    order: RunnerInvocationOrder,
    limits: EngineLimits,
    dead: bool,
    // Keeps the immutable engine and its epoch ticker alive independently
    // of both the facade and the compiled artifact. Declared last so field
    // drop order keeps enforcement alive until the store is gone.
    _shared: Arc<SharedEngine>,
}

impl std::fmt::Debug for RunnerInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunnerInstance")
            .field("stage", &self.order.stage())
            .field("dead", &self.dead)
            .finish_non_exhaustive()
    }
}

impl RunnerInstance {
    /// Whether the instance is dead and refuses further calls.
    pub const fn is_dead(&self) -> bool {
        self.dead
    }

    /// The current host-independent lifecycle stage of the order guard.
    pub const fn stage(&self) -> RunnerStage {
        self.order.stage()
    }

    /// Invokes runner `init` with validated v1 create parameters (WR-30:
    /// exactly zero bytes in schema/ABI v1).
    ///
    /// # Errors
    ///
    /// Input contract failure, `app-error`, `trap`, or `invalid-encoding`.
    pub fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_init_params_v1(params)?;
        self.order.begin(RunnerExport::Init)?;
        self.arm()?;
        let result = self.bindings.call_init(&mut self.store, params);
        self.complete_unit(RunnerExport::Init, result)
    }

    /// Invokes runner `load` with bounded committed state bytes.
    ///
    /// # Errors
    ///
    /// Input contract failure, `app-error`, `trap`, or `invalid-encoding`.
    pub fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_state_bytes(state)?;
        self.order.begin(RunnerExport::Load)?;
        self.arm()?;
        let result = self.bindings.call_load(&mut self.store, state);
        self.complete_unit(RunnerExport::Load, result)
    }

    /// Invokes runner `intent` with the validated final action segment and
    /// bounded payload bytes (WH-32).
    ///
    /// # Errors
    ///
    /// Input contract failure, `app-error`, `trap`, or `invalid-encoding`.
    pub fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        self.check_alive()?;
        validate_intent(method, payload)?;
        self.order.begin(RunnerExport::Intent)?;
        self.arm()?;
        let result = self.bindings.call_intent(&mut self.store, method, payload);
        self.complete_unit(RunnerExport::Intent, result)
    }

    /// Invokes runner `state` and returns the complete state bytes.
    ///
    /// Output bytes are validated against `MAX_STATE_BYTES` only; canonical
    /// root-node decoding with the instance schema registry is host
    /// transaction behavior (WH-1, WH-22) and stays outside this adapter.
    ///
    /// # Errors
    ///
    /// Contract failure, `trap`, or `invalid-encoding`.
    pub fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        self.check_alive()?;
        self.order.begin(RunnerExport::State)?;
        self.arm()?;
        let result = self.bindings.call_state(&mut self.store);
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(bytes) => match validate_state_bytes(&bytes) {
                Ok(()) => {
                    self.finish(RunnerExport::State, RunnerCompletion::Success)?;
                    Ok(bytes)
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }

    /// Host hook: the initialization or recovery transaction succeeded
    /// after its `state` read (WR-43).
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not exactly in the post-start
    /// `state`-read stage.
    pub fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.order.start_transaction_succeeded()?;
        Ok(())
    }

    /// Host hook: the initialization or recovery transaction failed after
    /// its `state` read, closing this instance's ordering guard.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not exactly in the post-start
    /// `state`-read stage.
    pub fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        self.order.start_transaction_failed()?;
        Ok(())
    }

    /// Host hook: closes one post-intent ordering boundary after its
    /// mandatory `state` read (WR-47, WH-9). Commit, no-commit, and error
    /// outcomes stay host transaction behavior.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not exactly in the post-intent
    /// `state`-read stage.
    pub fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.order.finish_intent_transaction()?;
        Ok(())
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

    fn mark_dead(&mut self) {
        self.dead = true;
        self.order.mark_dead();
    }

    /// Maps one invocation outcome after a trap or contract-violating
    /// output: the instance dies and the error class is returned.
    fn fail_dead(&mut self, error: WasmEngineError) -> WasmEngineError {
        self.mark_dead();
        error
    }

    /// Shared outcome mapping of `init`, `load`, and `intent`.
    fn complete_unit(
        &mut self,
        export: RunnerExport,
        result: Result<Result<(), String>, wasmtime::Error>,
    ) -> Result<(), WasmEngineError> {
        match result {
            Err(_) => Err(self.fail_dead(WasmEngineError::Trap)),
            Ok(Ok(())) => {
                self.finish(export, RunnerCompletion::Success)?;
                Ok(())
            }
            Ok(Err(guest_error)) => match validate_guest_error(&guest_error) {
                Ok(()) => {
                    self.finish(export, RunnerCompletion::AppError)?;
                    Err(WasmEngineError::AppError(guest_error))
                }
                Err(_) => Err(self.fail_dead(WasmEngineError::InvalidEncoding)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::WasmEngine;
    use crate::store::arm_invocation;

    use super::*;

    const RUNNER: &[u8] = include_bytes!("../fixtures/bin/runner.component.wasm");

    #[test]
    fn epoch_interrupt_survives_engine_and_compiled_artifact_drop() {
        let limits = EngineLimits {
            call_time_ms: 10,
            ..EngineLimits::default()
        };
        let compiled = {
            let engine = WasmEngine::new(limits).expect("engine with small time limit");
            let compiled = engine.compile_runner(RUNNER).expect("runner compiles");
            drop(engine);
            compiled
        };
        let mut instance = compiled.instantiate().expect("runner instantiates");
        drop(compiled);

        arm_invocation(&mut instance.store, instance.limits).expect("invocation arms");
        let result = instance.bindings.call_load(&mut instance.store, b"loop");
        let error = result.expect_err("infinite loop must trap");
        assert!(
            error.chain().any(|cause| {
                matches!(
                    cause.downcast_ref::<wasmtime::Trap>(),
                    Some(wasmtime::Trap::Interrupt)
                )
            }),
            "expected epoch interrupt rather than fuel exhaustion: {error:?}"
        );
    }
}
