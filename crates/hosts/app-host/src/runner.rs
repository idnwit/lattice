//! Object-safe runner invocation and instantiation ports.

use lattice_wasm_engine::{CompiledRunner, RunnerInstance, WasmEngineError};
use lattice_wasm_runtime::ProcessEvent;

use crate::process::ProcessRecovery;
use crate::reconcile::ProjectId;
use lattice_workspace::InstanceId;

/// Per-instance context passed to a runner factory at instantiation.
pub struct RunnerContext<'a> {
    /// The stable instance id.
    pub iid: &'a InstanceId,
    /// Bound project of a project-bound pane instance.
    pub project: Option<&'a ProjectId>,
    /// Canonical folder of the bound project, for project-scoped fs reads.
    pub project_root: Option<&'a str>,
    /// Resolved default working directory, when available.
    pub cwd: Option<String>,
    /// Retained journal snapshot when rebuilding from a live daemon.
    pub recovery: Option<&'a ProcessRecovery>,
}

/// Synchronous invocation port of one live runner component instance.
pub trait RunnerDriver {
    /// Invokes runner `init` with schema/ABI v1 parameters.
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes runner `load` with the last committed canonical state bytes.
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes runner `intent` with the final action segment and payload.
    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes 1.4.0 periodic runner `tick` export (WA-52, WR-98).
    ///
    /// Pre-1.4.0 drivers have no `tick` export and fail this default.
    fn tick(&mut self) -> Result<(), WasmEngineError> {
        Err(WasmEngineError::Engine)
    }
    /// Invokes runner `state` and returns complete state bytes.
    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError>;
    /// Invokes runner `init` in journal replay mode (WH-58).
    ///
    /// 1.0.0 drivers have no replay mode and fail this default.
    fn init_replay(&mut self, _params: &[u8]) -> Result<(), WasmEngineError> {
        Err(WasmEngineError::Engine)
    }
    /// Invokes runner `process_event` with a validated process event (WH-55).
    ///
    /// 1.0.0 drivers have no process-event export and fail this default.
    fn process_event(&mut self, _event: &ProcessEvent) -> Result<(), WasmEngineError> {
        Err(WasmEngineError::Engine)
    }
    /// Invokes runner `state-delta` after the post-transaction `state`
    /// (WH-51). Empty bytes select the root-set commit.
    fn state_delta(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        Ok(Vec::new())
    }
    /// Invokes runner `query` with the final action segment (WH-63).
    fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<Vec<u8>, WasmEngineError> {
        Err(WasmEngineError::Engine)
    }
    /// Marks the initialization transaction successful.
    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError>;
    /// Marks the initialization transaction failed after its state read.
    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError>;
    /// Closes the successful post-intent ordering boundary and commits any
    /// pending 1.1.0 process transaction effects.
    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError>;
    /// Closes a failed intent ordering boundary and discards any pending
    /// 1.1.0 process transaction effects and reservations.
    ///
    /// 1.0.0 drivers have no process transaction, so the default closes the
    /// ordering boundary through [`RunnerDriver::finish_intent_transaction`].
    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.finish_intent_transaction()
    }
    /// Closes a successful 1.4.0 `tick` ordering boundary and commits any
    /// pending process transaction effects (WR-98).
    fn finish_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.finish_intent_transaction()
    }
    /// Closes a failed 1.4.0 `tick` ordering boundary and discards effects
    /// (WR-98).
    fn abort_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.abort_intent_transaction()
    }
    /// Closes the successful process-event ordering boundary and commits any
    /// pending 1.1.0 process transaction effects (WH-55).
    fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.finish_intent_transaction()
    }
    /// Closes a failed process-event ordering boundary and discards effects.
    fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.abort_intent_transaction()
    }
    /// Discards a read-only query ordering boundary (WH-64).
    fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }
    /// Discards a failed read-only query boundary.
    fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        Ok(())
    }
    /// Consumes whether the last committed transaction requested finish
    /// (PR-50, WH-57).
    fn take_finish_committed(&mut self) -> bool {
        false
    }
    /// Whether the component instance is already dead.
    fn is_dead(&self) -> bool;
}

impl RunnerDriver for RunnerInstance {
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError> {
        RunnerInstance::init(self, params)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError> {
        RunnerInstance::load(self, state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError> {
        RunnerInstance::intent(self, method, payload)
    }

    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError> {
        RunnerInstance::state(self)
    }

    fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        RunnerInstance::start_transaction_succeeded(self)
    }

    fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        RunnerInstance::start_transaction_failed(self)
    }

    fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        RunnerInstance::finish_intent_transaction(self)
    }

    fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        RunnerInstance::finish_intent_transaction(self)
    }

    fn is_dead(&self) -> bool {
        RunnerInstance::is_dead(self)
    }
}

/// Factory port producing independent runner component instances.
pub trait RunnerFactory {
    /// Instantiates one fresh runner.
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError>;
    /// Instantiates one fresh runner with per-instance context such as its
    /// process journal id and recovery snapshot.
    ///
    /// Factories without context needs keep the default.
    fn instantiate_runner_with(
        &self,
        _context: &RunnerContext<'_>,
    ) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        self.instantiate_runner()
    }
}

impl RunnerFactory for CompiledRunner {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(CompiledRunner::instantiate(self)?))
    }
}
