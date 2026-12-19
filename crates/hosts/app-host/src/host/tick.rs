//! Periodic 1.4.0 host `tick` invocation and commit (WA-52, WA-53, WR-98).

use lattice_wasm_runtime::{IntentResult, validate_guest_error};
use lattice_workspace::InstanceId;

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::slot::GuestIntentOutcome;

use super::AppHost;

impl AppHost {
    /// Returns `(iid, tick_interval_ms)` for every live running or degraded
    /// instance whose selected package declares `[runner].tick_interval_ms`
    /// (MF-65, MF-68).
    pub fn tick_due_instances(&self) -> Vec<(String, u64)> {
        self.instances
            .iter()
            .filter_map(|(iid, slot)| {
                if !matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
                    || slot.runner.as_ref().is_none_or(|runner| runner.is_dead())
                {
                    return None;
                }
                let interval = self
                    .desired
                    .get(&slot.app_id)?
                    .manifest()
                    .tick_interval_ms()?;
                Some((iid.clone(), interval))
            })
            .collect()
    }

    /// Invokes one serialized `tick` transaction on a live 1.4.0 instance and
    /// commits any state change to its sync stream under the same rules as
    /// `intent` (WR-75, WR-98).
    ///
    /// Returns `None` when the instance is absent, not running, or failed
    /// during the transaction.
    pub fn tick_instance(&mut self, iid: &str) -> Option<IntentResult> {
        let can_tick = self.instances.get(iid).is_some_and(|slot| {
            matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
                && slot.runner.as_ref().is_some_and(|runner| !runner.is_dead())
        });
        if !can_tick {
            return None;
        }
        let outcome = self.invoke_guest_tick(iid);
        self.process_tick_outcome(iid, outcome)
    }

    fn invoke_guest_tick(&mut self, iid: &str) -> GuestIntentOutcome {
        let Some(runner) = self.instances.get_mut(iid).and_then(|s| s.runner.as_mut()) else {
            return GuestIntentOutcome::Failed {
                charge_guest: false,
            };
        };
        let app_error = match runner.tick() {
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

    fn process_tick_outcome(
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
            self.abort_tick_boundary(iid);
            self.fail_instance(iid, true);
            return None;
        }
        if message.is_none()
            && changed
            && !self.commit_changed_intent_state(iid, node, &state_bytes)
        {
            return None;
        }
        if !self.finish_tick_boundary(iid) {
            self.fail_instance(iid, false);
            return None;
        }
        self.valid_transaction_succeeded(iid);
        if let Some(valid) = InstanceId::new(iid) {
            self.check_runner_finish(&valid);
        }
        Some(message.map_or(IntentResult::Ok, IntentResult::Error))
    }

    fn finish_tick_boundary(&mut self, iid: &str) -> bool {
        let result = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.finish_tick_transaction());
        match result {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error));
                false
            }
            None => false,
        }
    }

    fn abort_tick_boundary(&mut self, iid: &str) -> bool {
        let result = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.abort_tick_transaction());
        match result {
            Some(Ok(())) => true,
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error));
                false
            }
            None => false,
        }
    }
}
