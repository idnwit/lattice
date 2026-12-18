//! Runner re-instantiation and recovery transaction mediation.

use lattice_sync_state::decode_node;
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;
use lattice_workspace::InstanceId;

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::process::ProcessRecovery;
use crate::runner::RunnerDriver;

use super::AppHost;

impl AppHost {
    /// Re-instantiates the runner and drives recovery. Process-using
    /// instances rebuild through a fresh daemon journal snapshot and
    /// `init_replay` (IDR-28, PR-55, WH-58); other instances use the WH-4
    /// `load` transaction.
    ///
    /// Every failed recovery attempt that is a WR-26 guest failure class
    /// charges the consecutive failure count once (WR-53); engine and host
    /// contract failures never charge it.
    pub(super) fn recover_instance(&mut self, iid: &str) {
        if self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.process_using)
        {
            self.recover_process_instance(iid);
            return;
        }
        let Some(valid) = InstanceId::new(iid) else {
            return;
        };
        loop {
            let Some(attempt) = self.recovery_attempt(iid) else {
                return;
            };
            let instantiated = {
                let context = self.runner_context(&valid, iid, None);
                attempt
                    .package
                    .runner_factory
                    .instantiate_runner_with(&context)
            };
            let mut runner = match instantiated {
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

    fn recover_process_instance(&mut self, iid: &str) {
        loop {
            let Some(attempt) = self.recovery_attempt(iid) else {
                return;
            };
            let Some(recovery) = self
                .recovery_source
                .as_mut()
                .and_then(|source| source.fresh_recovery(iid))
            else {
                self.host_error = Some(AppHostError::ProcessRecoveryUnavailable);
                return;
            };
            let Some(valid) = InstanceId::new(iid) else {
                return;
            };
            let instantiated = {
                let context = self.runner_context(&valid, iid, Some(&recovery));
                attempt
                    .package
                    .runner_factory
                    .instantiate_runner_with(&context)
            };
            let mut runner = match instantiated {
                Ok(runner) => runner,
                Err(error) => {
                    self.host_error = Some(AppHostError::Runner(error));
                    return;
                }
            };
            match run_process_recovery_transaction(
                runner.as_mut(),
                &recovery,
                &attempt.committed,
                &attempt.registry,
            ) {
                Ok(()) => {
                    self.process_recovery_succeeded(&valid, runner, recovery.degraded());
                    return;
                }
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
        if slot.committed_state.is_empty() {
            return None;
        }
        let package = slot.package.clone()?;
        Some(RecoveryAttempt {
            committed: slot.committed_state.clone(),
            registry: (package.registry)(),
            package,
        })
    }

    fn recovery_succeeded(&mut self, iid: &str, runner: Box<dyn RunnerDriver>) {
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.runner = Some(runner);
            slot.failure_count = 0;
        }
    }

    fn process_recovery_succeeded(
        &mut self,
        iid: &InstanceId,
        runner: Box<dyn RunnerDriver>,
        degraded: bool,
    ) {
        if let Some(slot) = self.instances.get_mut(iid.as_str()) {
            slot.runner = Some(runner);
            slot.failure_count = 0;
        }
        if degraded {
            let key = iid.as_str();
            let projection = self.directory_projection_with(Some((key, InstancePhase::Degraded)));
            match self.commit_directory_projection(projection) {
                Ok(()) => {
                    if let Some(slot) = self.instances.get_mut(key) {
                        slot.phase = InstancePhase::Degraded;
                    }
                }
                Err(error) => self.directory_error = Some(error),
            }
        }
        self.check_runner_finish(iid);
    }

    pub(super) fn charge_recovery_failure(&mut self, iid: &str) {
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
        // still closes the component if a non-conforming test driver does.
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

/// Drives one process-using recovery: `init_replay`, filtered current
/// journal events, one canonical state read, byte equality with committed
/// state, and replay transaction commit (IDR-28, PR-55, WH-58/59).
fn run_process_recovery_transaction(
    runner: &mut dyn RunnerDriver,
    recovery: &ProcessRecovery,
    committed: &[u8],
    registry: &lattice_sync_state::Registry,
) -> Result<(), AppHostError> {
    if let Err(error) = runner.init_replay(&[]) {
        return Err(AppHostError::Runner(error));
    }
    for event in recovery.replay_events() {
        if let Err(error) = runner.process_event(&event) {
            return Err(AppHostError::Runner(error));
        }
    }
    let state_bytes = match runner.state() {
        Ok(bytes) => bytes,
        Err(error) => return Err(AppHostError::Runner(error)),
    };
    if let Err(source) = decode_node(&state_bytes, registry) {
        drop(runner.start_transaction_failed());
        return Err(AppHostError::InvalidStateEncoding(source));
    }
    if state_bytes != committed {
        drop(runner.start_transaction_failed());
        return Err(AppHostError::RecoveryMismatch);
    }
    runner
        .start_transaction_succeeded()
        .map_err(AppHostError::Runner)
}
