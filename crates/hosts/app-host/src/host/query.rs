//! Read-only app query dispatch and response (WH-63 to WH-69, WR-71).

use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::MAX_INTENT_BYTES;
use lattice_wasm_runtime::{encode_intent_result, parse_app_intent_method, validate_guest_error};

use super::AppHost;

impl AppHost {
    /// Handles one `app.<app>.<iid>.<action>` call and returns its canonical
    /// response bytes: an `IntentResult` for intents, or raw app-owned query
    /// bytes for manifest-declared queries (WH-63, WH-64).
    pub fn handle_app_call(&mut self, method: &str, payload: &[u8]) -> Option<Vec<u8>> {
        let parsed = parse_app_intent_method(method).ok()?;
        if payload.len() > MAX_INTENT_BYTES {
            return None;
        }
        let is_query = self
            .instances
            .get(parsed.iid.as_str())
            .is_some_and(|slot| slot.queries.iter().any(|action| action == &parsed.action));
        if !is_query {
            return self
                .handle_intent_method(method, payload)
                .map(|result| encode_intent_result(&result));
        }
        if !self.can_dispatch(&parsed) {
            return None;
        }
        let iid = parsed.iid.as_str().to_owned();
        self.invoke_query(&iid, &parsed.action, payload)
    }

    fn invoke_query(&mut self, iid: &str, action: &str, payload: &[u8]) -> Option<Vec<u8>> {
        let runner = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())?;
        let result = runner.query(action, payload);
        match result {
            Ok(bytes) => self.complete_query_ok(iid, bytes),
            Err(WasmEngineError::AppError(message)) if validate_guest_error(&message).is_ok() => {
                self.complete_query_error(iid);
                None
            }
            Err(error) => {
                self.fail_instance(iid, error.failure_class().is_some());
                None
            }
        }
    }

    fn complete_query_ok(&mut self, iid: &str, response: Vec<u8>) -> Option<Vec<u8>> {
        let state = match self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.state())
        {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                let charge = error.failure_class().is_some();
                self.host_error = Some(crate::error::AppHostError::Runner(error));
                self.fail_instance(iid, charge);
                return None;
            }
            None => return None,
        };
        let unchanged = self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.committed_state == state);
        if !unchanged {
            let closed = self
                .instances
                .get_mut(iid)
                .and_then(|slot| slot.runner.as_mut())
                .map(|runner| runner.abort_query_transaction());
            if let Some(Err(error)) = closed {
                self.host_error = Some(crate::error::AppHostError::Runner(error));
            } else {
                self.host_error = Some(crate::error::AppHostError::InvalidStateDelta);
            }
            self.fail_instance(iid, true);
            return None;
        }
        let boundary = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.finish_query_transaction());
        match boundary {
            Some(Ok(())) => Some(response),
            Some(Err(error)) => {
                self.host_error = Some(crate::error::AppHostError::Runner(error));
                self.fail_instance(iid, false);
                None
            }
            None => None,
        }
    }

    fn complete_query_error(&mut self, iid: &str) {
        let state = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.state());
        match state {
            Some(Ok(bytes)) => self.reject_query_state(iid, &bytes),
            Some(Err(error)) => {
                self.fail_instance(iid, error.failure_class().is_some());
            }
            None => {}
        }
    }

    fn reject_query_state(&mut self, iid: &str, state: &[u8]) {
        let unchanged = self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.committed_state == state);
        let boundary = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.abort_query_transaction());
        if !unchanged {
            if let Some(Err(error)) = boundary {
                self.host_error = Some(crate::error::AppHostError::Runner(error));
            } else {
                self.host_error = Some(crate::error::AppHostError::InvalidStateDelta);
            }
            self.fail_instance(iid, true);
            return;
        }
        if let Some(Err(error)) = boundary {
            self.host_error = Some(crate::error::AppHostError::Runner(error));
            self.fail_instance(iid, false);
        }
    }
}
