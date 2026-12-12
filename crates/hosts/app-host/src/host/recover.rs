//! Runner re-instantiation and recovery transaction mediation.

use lattice_sync_state::decode_node;
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;

use crate::error::AppHostError;
use crate::runner::RunnerDriver;

use super::AppHost;

impl AppHost {
    /// Re-instantiates the runner and drives the recovery transaction of WH-4
    /// until it succeeds, the guest failure budget is exhausted, or a
    /// host-side failure makes retrying meaningless.
    ///
    /// Every failed recovery transaction that is a WR-26 guest failure class
    /// charges the consecutive failure count once (WR-53); engine and host
    /// contract failures never charge it. The loop is bounded because every
    /// iteration either charges one guest failure against the finite budget
    /// or returns immediately.
    pub(super) fn recover_instance(&mut self, iid: &str) {
        loop {
            let Some(attempt) = self.recovery_attempt(iid) else {
                return;
            };
            let mut runner = match attempt.package.runner_factory.instantiate_runner() {
                Ok(runner) => runner,
                Err(error) => {
                    self.host_error = Some(AppHostError::Runner(error));
                    return;
                }
            };
            match run_recovery_transaction(runner.as_mut(), &attempt.committed, &attempt.registry) {
                Ok(()) => return self.recovery_succeeded(iid, runner),
                Err(error) if error.charges_runner_failure() => {
                    self.charge_recovery_failure(iid);
                }
                Err(error) => {
                    self.host_error = Some(error);
                    return;
                }
            }
        }
    }

    /// Collects the immutable inputs of one bounded recovery attempt, or
    /// `None` when no recovery is currently meaningful.
    fn recovery_attempt(&self, iid: &str) -> Option<RecoveryAttempt> {
        let slot = self.instances.get(iid)?;
        if slot.failure_count >= MAX_CONSECUTIVE_RUNNER_FAILURES {
            return None;
        }
        // WH-6: recovery never invokes `load` without committed state.
        // Post-start failures always carry the tip-0 committed state, so
        // an empty committed state means there is nothing to recover.
        if slot.committed_state.is_empty() {
            return None;
        }
        let package = self.packages.get(&slot.app_id)?.clone();
        Some(RecoveryAttempt {
            committed: slot.committed_state.clone(),
            registry: (slot.schema_registry)(),
            package,
        })
    }

    fn recovery_succeeded(&mut self, iid: &str, runner: Box<dyn RunnerDriver>) {
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.runner = Some(runner);
            slot.failure_count = 0;
        }
    }

    fn charge_recovery_failure(&mut self, iid: &str) {
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.failure_count = slot.failure_count.saturating_add(1);
        }
    }
}

struct RecoveryAttempt {
    committed: Vec<u8>,
    registry: lattice_sync_state::Registry,
    package: crate::package::AppPackage,
}

/// Drives one recovery transaction: `load` of the committed bytes, exactly
/// one `state` read, canonical validation, and the WH-4 equality check.
fn run_recovery_transaction(
    runner: &mut dyn RunnerDriver,
    committed: &[u8],
    registry: &lattice_sync_state::Registry,
) -> Result<(), AppHostError> {
    let fail = |runner: &mut dyn RunnerDriver, error: AppHostError| {
        // A conforming driver never fails this hook; dropping the runner
        // still closes the component if a non-conforming driver does.
        drop(runner.start_transaction_failed());
        error
    };
    if let Err(error) = runner.load(committed) {
        return Err(AppHostError::Runner(error));
    }
    let state_bytes = match runner.state() {
        Ok(bytes) => bytes,
        Err(error) => return Err(AppHostError::Runner(error)),
    };
    if let Err(source) = decode_node(&state_bytes, registry) {
        return Err(fail(runner, AppHostError::InvalidStateEncoding(source)));
    }
    if state_bytes != committed {
        return Err(fail(runner, AppHostError::RecoveryMismatch));
    }
    runner
        .start_transaction_succeeded()
        .map_err(AppHostError::Runner)
}
