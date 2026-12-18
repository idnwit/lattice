//! Live process-runner suspension and journal-backed rebuild on
//! `latticed-proc` disconnect and reconnect (LD-29, LD-30, IDR-27, PR-38,
//! PR-55, PR-67).

use std::collections::BTreeMap;

use lattice_sync_state::{Node, Registry, decode_node};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::{MAX_CONSECUTIVE_RUNNER_FAILURES, ProcessError};
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::process::ProcessRecovery;
use crate::runner::RunnerDriver;
use crate::state_batch::root_set_batch;

use super::AppHost;

/// Outcome of rebuilding live process-using runners after daemon reconnect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReconnectOutcome {
    /// Process-using instances rebuilt from surviving journals.
    pub rebuilt: usize,
    /// Process-using instances marked `failed` because their journal was
    /// missing or replay failed.
    pub failed: usize,
}

/// Result of attempting to rebuild live process-using instances on reconnect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReconnectInstances {
    /// Rebuilt surviving instances and committed any missing/failed ones.
    Completed(ReconnectOutcome),
    /// Connecting a runner's process host to the daemon socket failed
    /// mid-reconnect; the caller should retry with backoff.
    DaemonUnavailable,
}

enum ReconnectStep {
    Rebuilt,
    Failed,
    DaemonUnavailable,
}

impl AppHost {
    /// Detaches runners from live process-using instances while reconnecting
    /// to `latticed-proc`, preserving their phases and sync streams so
    /// incoming intents reset cleanly instead of touching a closed daemon
    /// socket (LD-29).
    pub fn suspend_process_runners(&mut self) {
        for slot in self.instances.values_mut() {
            if slot.process_using
                && matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
            {
                slot.runner = None;
            }
        }
    }

    /// Rebuilds live process-using runners from surviving daemon journals on
    /// reconnect, keeping sync stream incarnations intact and marking any
    /// instance whose journal is missing or unrecoverable as `failed` (LD-29,
    /// LD-30, IDR-27, PR-38).
    pub fn reconnect_process_instances(
        &mut self,
        recoveries: &BTreeMap<String, ProcessRecovery>,
    ) -> ReconnectInstances {
        let targets: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, slot)| {
                slot.process_using
                    && matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
            })
            .map(|(key, _)| key.clone())
            .collect();
        let mut outcome = ReconnectOutcome::default();
        for key in targets {
            let Some(recovery) = recoveries.get(&key) else {
                self.mark_reconnect_failed(&key);
                outcome.failed = outcome.failed.saturating_add(1);
                continue;
            };
            match self.reconnect_one_instance(&key, recovery) {
                ReconnectStep::Rebuilt => {
                    outcome.rebuilt = outcome.rebuilt.saturating_add(1);
                }
                ReconnectStep::Failed => {
                    self.mark_reconnect_failed(&key);
                    outcome.failed = outcome.failed.saturating_add(1);
                }
                ReconnectStep::DaemonUnavailable => {
                    self.commit_directory_on_failures(outcome.failed);
                    return ReconnectInstances::DaemonUnavailable;
                }
            }
        }
        self.commit_directory_on_failures(outcome.failed);
        ReconnectInstances::Completed(outcome)
    }

    fn commit_directory_on_failures(&mut self, failed: usize) {
        if failed > 0
            && let Err(error) = self.commit_directory()
        {
            self.directory_error = Some(error);
        }
    }

    fn reconnect_one_instance(&mut self, iid: &str, recovery: &ProcessRecovery) -> ReconnectStep {
        let Some(valid) = InstanceId::new(iid) else {
            return ReconnectStep::Failed;
        };
        loop {
            let Some(attempt) = self.reconnect_attempt(iid) else {
                return ReconnectStep::Failed;
            };
            let mut runner = match self.instantiate_reconnect(&valid, iid, &attempt, recovery) {
                Ok(runner) => runner,
                Err(step) => return step,
            };
            match run_reconnect_replay(runner.as_mut(), recovery, &attempt.registry) {
                Ok((state_bytes, node)) => {
                    return self.finish_reconnect(
                        &valid,
                        iid,
                        runner,
                        state_bytes,
                        node,
                        recovery.degraded(),
                    );
                }
                Err(error) if error.charges_runner_failure() => {
                    self.charge_recovery_failure(iid);
                }
                Err(error) => {
                    self.host_error = Some(error);
                    return ReconnectStep::Failed;
                }
            }
        }
    }

    fn instantiate_reconnect(
        &mut self,
        valid: &InstanceId,
        iid: &str,
        attempt: &ReconnectAttempt,
        recovery: &ProcessRecovery,
    ) -> Result<Box<dyn RunnerDriver>, ReconnectStep> {
        let context = self.runner_context(valid, iid, Some(recovery));
        attempt
            .package
            .runner_factory
            .instantiate_runner_with(&context)
            .map_err(|error| {
                if matches!(error, WasmEngineError::Process(ProcessError::SpawnFailed)) {
                    ReconnectStep::DaemonUnavailable
                } else {
                    self.host_error = Some(AppHostError::Runner(error));
                    ReconnectStep::Failed
                }
            })
    }

    fn finish_reconnect(
        &mut self,
        valid: &InstanceId,
        iid: &str,
        runner: Box<dyn RunnerDriver>,
        state_bytes: Vec<u8>,
        node: Node,
        degraded: bool,
    ) -> ReconnectStep {
        let changed = self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.committed_state != state_bytes);
        if changed {
            let stream = instance_state_stream_name(valid);
            if let Err(error) = self.owner.apply(&stream, &root_set_batch(node)) {
                self.host_error = Some(AppHostError::Owner(error));
                return ReconnectStep::Failed;
            }
        }
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.runner = Some(runner);
            slot.committed_state = state_bytes;
            slot.failure_count = 0;
        }
        if degraded
            && self
                .instances
                .get(iid)
                .is_some_and(|slot| slot.phase == InstancePhase::Running)
        {
            let projection = self.directory_projection_with(Some((iid, InstancePhase::Degraded)));
            match self.commit_directory_projection(projection) {
                Ok(()) => {
                    if let Some(slot) = self.instances.get_mut(iid) {
                        slot.phase = InstancePhase::Degraded;
                    }
                }
                Err(error) => self.directory_error = Some(error),
            }
        }
        self.check_runner_finish(valid);
        ReconnectStep::Rebuilt
    }

    fn mark_reconnect_failed(&mut self, iid: &str) {
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.runner = None;
            slot.phase = InstancePhase::Failed;
        }
    }

    fn reconnect_attempt(&self, iid: &str) -> Option<ReconnectAttempt> {
        let slot = self.instances.get(iid)?;
        if slot.failure_count >= MAX_CONSECUTIVE_RUNNER_FAILURES {
            return None;
        }
        let package = slot.package.clone()?;
        Some(ReconnectAttempt {
            registry: (package.registry)(),
            package,
        })
    }
}

struct ReconnectAttempt {
    registry: Registry,
    package: crate::package::AppPackage,
}

fn run_reconnect_replay(
    runner: &mut dyn RunnerDriver,
    recovery: &ProcessRecovery,
    registry: &Registry,
) -> Result<(Vec<u8>, Node), AppHostError> {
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
    let node = match decode_node(&state_bytes, registry) {
        Ok(node) => node,
        Err(source) => {
            drop(runner.start_transaction_failed());
            return Err(AppHostError::InvalidStateEncoding(source));
        }
    };
    runner
        .start_transaction_succeeded()
        .map_err(AppHostError::Runner)?;
    Ok((state_bytes, node))
}
