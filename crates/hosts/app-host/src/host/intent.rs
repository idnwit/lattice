//! Intent dispatch, validation, commit, and response mediation.

use lattice_sync_state::{Node, decode_node};
use lattice_wasm_runtime::{AppIntentMethod, IntentResult, validate_guest_error};
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::slot::GuestIntentOutcome;
use crate::state_batch::root_set_batch;

use super::AppHost;

impl AppHost {
    pub(super) fn can_dispatch(&self, parsed: &AppIntentMethod) -> bool {
        self.instances.get(parsed.iid.as_str()).is_some_and(|slot| {
            slot.app_id == parsed.app_id
                && matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
                && slot.runner.as_ref().is_some_and(|runner| !runner.is_dead())
        })
    }

    pub(super) fn invoke_guest_intent(
        &mut self,
        iid: &str,
        action: &str,
        payload: &[u8],
    ) -> GuestIntentOutcome {
        let Some(slot) = self.instances.get_mut(iid) else {
            return GuestIntentOutcome::Failed {
                charge_guest: false,
            };
        };
        let Some(runner) = slot.runner.as_mut() else {
            return GuestIntentOutcome::Failed {
                charge_guest: false,
            };
        };
        let app_error = match runner.intent(action, payload) {
            Ok(()) => None,
            Err(lattice_wasm_engine::WasmEngineError::AppError(message))
                if validate_guest_error(&message).is_ok() =>
            {
                Some(message)
            }
            Err(error) => {
                return GuestIntentOutcome::Failed {
                    charge_guest: error.failure_class().is_some(),
                };
            }
        };
        match runner.state() {
            Ok(state_bytes) => match app_error {
                Some(message) => GuestIntentOutcome::AppError {
                    message,
                    state_bytes,
                },
                None => GuestIntentOutcome::Success { state_bytes },
            },
            Err(error) => GuestIntentOutcome::Failed {
                charge_guest: error.failure_class().is_some(),
            },
        }
    }

    pub(super) fn process_intent_outcome(
        &mut self,
        iid: &str,
        outcome: GuestIntentOutcome,
    ) -> Option<IntentResult> {
        let (message, state_bytes) = match outcome {
            GuestIntentOutcome::Success { state_bytes } => (None, state_bytes),
            GuestIntentOutcome::AppError {
                message,
                state_bytes,
            } => (Some(message), state_bytes),
            GuestIntentOutcome::Failed { charge_guest } => {
                self.fail_instance(iid, charge_guest);
                return None;
            }
        };
        let node = self.decode_intent_state(iid, &state_bytes)?;
        let changed = self.state_changed(iid, &state_bytes)?;
        if message.is_some() && changed {
            self.abort_boundary_then_fail(iid);
            return None;
        }
        if message.is_none()
            && changed
            && !self.commit_instance_state(iid, node, state_bytes.clone())
        {
            return None;
        }
        if !self.finish_intent_boundary(iid) {
            self.fail_instance(iid, false);
            return None;
        }
        self.valid_transaction_succeeded(iid);
        Some(message.map_or(IntentResult::Ok, IntentResult::Error))
    }

    fn decode_intent_state(&mut self, iid: &str, state_bytes: &[u8]) -> Option<Node> {
        let registry = self
            .instances
            .get(iid)
            .and_then(|slot| slot.package.as_ref())
            .map(|package| (package.registry)())?;
        match decode_node(state_bytes, &registry) {
            Ok(node) => Some(node),
            Err(_) => {
                self.abort_boundary_then_fail(iid);
                None
            }
        }
    }

    fn state_changed(&self, iid: &str, state_bytes: &[u8]) -> Option<bool> {
        self.instances
            .get(iid)
            .map(|slot| slot.committed_state != state_bytes)
    }

    fn commit_instance_state(&mut self, iid: &str, node: Node, state_bytes: Vec<u8>) -> bool {
        let Some(valid_iid) = InstanceId::new(iid) else {
            self.abort_intent_boundary(iid);
            return false;
        };
        let stream = instance_state_stream_name(&valid_iid);
        let batch = root_set_batch(node);
        if let Err(error) = self.owner.apply(&stream, &batch) {
            self.host_error = Some(AppHostError::Owner(error));
            // WH-40: this host commit failure is outside guest failure classes;
            // discard any 1.1.0 process transaction effects and reservations.
            self.abort_intent_boundary(iid);
            return false;
        }
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.committed_state = state_bytes;
        }
        true
    }
}
