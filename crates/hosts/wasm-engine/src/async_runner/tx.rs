//! Host-visible transaction outcome hooks for 1.3.0 async runner instances.

use super::AsyncRunnerInstance;
use crate::error::WasmEngineError;

impl AsyncRunnerInstance {
    /// Host hook: start transaction succeeded (WR-43).
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-start state stage,
    /// or [`WasmEngineError::Process`] when the process host commit fails.
    pub fn start_transaction_succeeded(&mut self) -> Result<(), WasmEngineError> {
        self.order.start_transaction_succeeded()?;
        self.commit_process_transaction()
    }

    /// Host hook: start transaction failed after its state read.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-start state stage.
    pub fn start_transaction_failed(&mut self) -> Result<(), WasmEngineError> {
        let result = self.order.start_transaction_failed();
        self.abort_process_transaction();
        result?;
        Ok(())
    }

    /// Host hook: commits one intent transaction after host state commit.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage,
    /// or [`WasmEngineError::Process`] when the process host commit fails.
    pub fn finish_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        if let Err(error) = self.order.finish_intent_transaction() {
            self.abort_process_transaction();
            return Err(error.into());
        }
        self.commit_process_transaction()
    }

    /// Host hook: discards one failed intent transaction and closes its
    /// ordering boundary.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage.
    pub fn abort_intent_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.abort_process_transaction();
        self.order.finish_intent_transaction()?;
        Ok(())
    }

    /// Host hook: commits one `tick` transaction after host state commit
    /// (WR-98).
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-tick state stage,
    /// or [`WasmEngineError::Process`] when the process host commit fails.
    pub fn finish_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        if let Err(error) = self.order.finish_tick_transaction() {
            self.abort_process_transaction();
            return Err(error.into());
        }
        self.commit_process_transaction()
    }

    /// Host hook: discards one failed `tick` transaction boundary (WR-98).
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-tick state stage.
    pub fn abort_tick_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.abort_process_transaction();
        self.order.finish_tick_transaction()?;
        Ok(())
    }

    /// Host hook: commits one `process-event` transaction after host commit.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage,
    /// or [`WasmEngineError::Process`] when the process host commit fails.
    pub fn finish_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        if let Err(error) = self.order.finish_process_event_transaction() {
            self.abort_process_transaction();
            return Err(error.into());
        }
        self.commit_process_transaction()
    }

    /// Host hook: discards one failed `process-event` transaction.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage.
    pub fn abort_process_event_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.abort_process_transaction();
        self.order.finish_process_event_transaction()?;
        Ok(())
    }

    /// Host hook: closes one read-only query transaction boundary.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage.
    pub fn finish_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.order.finish_query_transaction()?;
        Ok(())
    }

    /// Host hook: discards one failed query transaction boundary.
    ///
    /// # Errors
    ///
    /// Contract failure when the guard is not in the post-state-read stage.
    pub fn abort_query_transaction(&mut self) -> Result<(), WasmEngineError> {
        self.order.finish_query_transaction()?;
        Ok(())
    }

    fn commit_process_transaction(&mut self) -> Result<(), WasmEngineError> {
        let outcome = match self.store.as_mut() {
            Some(store) => store.data_mut().commit_process_transaction(),
            None => Ok(()),
        };
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => Err(self.fail_dead(WasmEngineError::Process(error))),
        }
    }
}
