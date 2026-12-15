//! Object-safe runner invocation and instantiation ports.

use lattice_wasm_engine::{CompiledRunner, RunnerInstance, WasmEngineError};

/// Synchronous invocation port of one live runner component instance.
pub trait RunnerDriver {
    /// Invokes runner `init` with schema/ABI v1 parameters.
    fn init(&mut self, params: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes runner `load` with the last committed canonical state bytes.
    fn load(&mut self, state: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes runner `intent` with the final action segment and payload.
    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), WasmEngineError>;
    /// Invokes runner `state` and returns complete state bytes.
    fn state(&mut self) -> Result<Vec<u8>, WasmEngineError>;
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
}

impl RunnerFactory for CompiledRunner {
    fn instantiate_runner(&self) -> Result<Box<dyn RunnerDriver>, WasmEngineError> {
        Ok(Box::new(CompiledRunner::instantiate(self)?))
    }
}
