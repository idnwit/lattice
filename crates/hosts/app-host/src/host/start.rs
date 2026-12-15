//! Runner initialization transaction mediation.

use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Node, Registry, decode_node};
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::package::AppPackage;
use crate::runner::RunnerDriver;
use crate::slot::{InstanceShape, InstanceSlot, StartedRunner};

use super::AppHost;

impl AppHost {
    pub(super) fn insert_starting_slot(
        &mut self,
        package: &AppPackage,
        key: &str,
        shape: InstanceShape,
        incarnation: u64,
        process_using: bool,
        queries: Vec<String>,
    ) {
        self.instances.insert(
            key.to_owned(),
            InstanceSlot {
                app_id: package.app_id.clone(),
                package_id: package.package_id.clone(),
                package: Some(package.clone()),
                shape,
                incarnation,
                phase: InstancePhase::Starting,
                runner: None,
                committed_state: Vec::new(),
                failure_count: 0,
                process_using,
                queries,
                closing_mode: None,
                finish_requested: false,
            },
        );
    }

    /// Runs one initialization transaction. A failure carries whether tip-0
    /// registration had already completed, since only failures before it are
    /// guest-chargeable initialization failures (WH-43).
    fn initialize_instance(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
    ) -> Result<StartedRunner, StartFailure> {
        let instantiated = {
            let context = self.runner_context(iid, iid.as_str(), None);
            package.runner_factory.instantiate_runner_with(&context)
        };
        let mut runner = instantiated
            .map_err(|error| StartFailure::unregistered(AppHostError::Runner(error)))?;
        runner
            .init(&[])
            .map_err(|error| StartFailure::unregistered(AppHostError::Runner(error)))?;
        let state_bytes = runner
            .state()
            .map_err(|error| StartFailure::unregistered(AppHostError::Runner(error)))?;
        let registry = (package.registry)();
        let initial = match decode_node(&state_bytes, &registry) {
            Ok(node) => node,
            Err(source) => {
                runner
                    .start_transaction_failed()
                    .map_err(|error| StartFailure::unregistered(AppHostError::Runner(error)))?;
                return Err(StartFailure::unregistered(
                    AppHostError::InvalidStateEncoding(source),
                ));
            }
        };
        self.register_instance_stream(iid, incarnation, package.schema_version, initial, registry)
            .map_err(|error| {
                // A conforming driver never fails this hook; dropping the runner still
                // closes the component if a non-conforming test driver does.
                drop(runner.start_transaction_failed());
                StartFailure::unregistered(AppHostError::Owner(error))
            })?;
        runner
            .start_transaction_succeeded()
            .map_err(|error| StartFailure {
                error: AppHostError::Runner(error),
                registered: true,
            })?;
        Ok(StartedRunner {
            runner,
            state_bytes,
        })
    }

    pub(super) fn register_instance_stream(
        &mut self,
        iid: &InstanceId,
        incarnation: u64,
        schema_version: u32,
        initial: Node,
        registry: Registry,
    ) -> Result<(), lattice_sync_owner::OwnerError> {
        self.owner.register_stream(StreamSpec::memory(
            instance_state_stream_name(iid),
            incarnation,
            schema_version,
            initial,
            registry,
        ))
    }

    /// Runs the initialization or journal-replay start transaction. When a
    /// retained journal snapshot exists for a process-using instance, the
    /// replay path runs; otherwise live initialization retries guest-class
    /// failures within the budget (WH-7, WH-26, PR-55, WH-58).
    pub(super) fn run_start_attempts(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
        key: &str,
    ) -> Result<(), AppHostError> {
        let recovery = self
            .instances
            .get(key)
            .filter(|slot| slot.process_using)
            .and_then(|_| self.process_recoveries.get(key).cloned());
        if let Some(recovery) = recovery {
            return self.run_replay_start(iid, package, incarnation, key, &recovery);
        }
        self.run_live_start_attempts(iid, package, incarnation, key)
    }

    fn run_live_start_attempts(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
        key: &str,
    ) -> Result<(), AppHostError> {
        loop {
            match self.initialize_instance(iid, package, incarnation) {
                Ok(started) => return self.finish_live_start(iid, key, started),
                Err(StartFailure {
                    error,
                    registered: true,
                }) => return self.fail_registered_start(iid, key, error),
                Err(StartFailure { error, .. }) => {
                    if !self.retry_live_failure(key, &error) {
                        return self.fail_start(key, error);
                    }
                }
            }
        }
    }

    fn finish_live_start(
        &mut self,
        iid: &InstanceId,
        key: &str,
        started: StartedRunner,
    ) -> Result<(), AppHostError> {
        let outcome = self.finish_successful_start(iid, key, started);
        if outcome.is_ok() {
            self.check_runner_finish(iid);
        }
        outcome
    }

    fn retry_live_failure(&mut self, key: &str, error: &AppHostError) -> bool {
        if error.charges_runner_failure() {
            if let Some(slot) = self.instances.get_mut(key) {
                slot.failure_count = slot.failure_count.saturating_add(1);
            }
            return self
                .instances
                .get(key)
                .is_some_and(|slot| slot.failure_count < MAX_CONSECUTIVE_RUNNER_FAILURES);
        }
        self.host_error = Some(error.clone());
        false
    }

    pub(super) fn fail_start(
        &mut self,
        key: &str,
        error: AppHostError,
    ) -> Result<(), AppHostError> {
        if let Some(slot) = self.instances.get_mut(key) {
            slot.phase = InstancePhase::Failed;
        }
        if let Err(commit_error) = self.commit_directory() {
            self.directory_error = Some(commit_error);
        }
        Err(error)
    }

    /// WH-43: a start failure after tip-0 registration is a host failure.
    /// The runner is already dropped by the caller, the guest is not
    /// charged, the registered state stream is removed so it never lingers
    /// without a live instance, and the instance enters phase `failed`.
    pub(super) fn fail_registered_start(
        &mut self,
        iid: &InstanceId,
        key: &str,
        error: AppHostError,
    ) -> Result<(), AppHostError> {
        self.owner.remove_stream(&instance_state_stream_name(iid));
        if let Some(slot) = self.instances.get_mut(key) {
            slot.runner = None;
            slot.committed_state.clear();
        }
        self.host_error = Some(error.clone());
        self.fail_start(key, error)
    }

    /// Commits the `running` projection, then installs the runner and marks
    /// the slot running. The slot never holds the runner or committed state
    /// ahead of the committed `running` record (WH-27, WH-43).
    pub(super) fn finish_successful_start(
        &mut self,
        iid: &InstanceId,
        key: &str,
        started: StartedRunner,
    ) -> Result<(), AppHostError> {
        let projection = self.directory_projection_with(Some((key, InstancePhase::Running)));
        if let Err(error) = self.commit_directory_projection(projection) {
            drop(started);
            return self.fail_registered_start(iid, key, AppHostError::Owner(error));
        }
        if let Some(slot) = self.instances.get_mut(key) {
            slot.runner = Some(started.runner);
            slot.committed_state = started.state_bytes;
            slot.failure_count = 0;
            slot.phase = InstancePhase::Running;
        }
        Ok(())
    }

    /// Runs one journal-replay start transaction for a process-using
    /// instance with a surviving daemon journal (PR-55, PR-56, WH-58 to
    /// WH-60): `init` in replay mode, filtered retained events, one `state`
    /// read, tip-0 registration, process-transaction commit, then `running`
    /// (and `degraded` after it when the snapshot had a gap or trimmed
    /// prefix).
    fn run_replay_start(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
        key: &str,
        recovery: &crate::process::ProcessRecovery,
    ) -> Result<(), AppHostError> {
        let mut runner = match self.instantiate_replay_runner(iid, package, key, recovery) {
            Ok(runner) => runner,
            Err(error) => return self.fail_start(key, error),
        };
        if let Err(error) = runner.init_replay(&[]) {
            return self.fail_start(key, AppHostError::Runner(error));
        }
        if let Err(error) = replay_events(runner.as_mut(), recovery) {
            return self.fail_start(key, error);
        }
        let (state_bytes, registry, initial) = match read_replay_state(runner.as_mut(), package) {
            Ok(state) => state,
            Err(error) => return self.fail_start(key, error),
        };
        if let Err(error) = self.register_instance_stream(
            iid,
            incarnation,
            package.schema_version,
            initial,
            registry,
        ) {
            drop(runner.start_transaction_failed());
            return self.fail_start(key, AppHostError::Owner(error));
        }
        if let Err(error) = runner.start_transaction_succeeded() {
            drop(runner);
            return self.fail_registered_start(iid, key, AppHostError::Runner(error));
        }
        let started = StartedRunner {
            runner,
            state_bytes,
        };
        self.finish_successful_start(iid, key, started)?;
        if recovery.degraded() {
            self.commit_degraded(key);
        }
        self.check_runner_finish(iid);
        Ok(())
    }

    fn instantiate_replay_runner(
        &self,
        iid: &InstanceId,
        package: &AppPackage,
        key: &str,
        recovery: &crate::process::ProcessRecovery,
    ) -> Result<Box<dyn RunnerDriver>, AppHostError> {
        let context = self.runner_context(iid, key, Some(recovery));
        package
            .runner_factory
            .instantiate_runner_with(&context)
            .map_err(AppHostError::Runner)
    }

    fn commit_degraded(&mut self, key: &str) {
        let projection = self.directory_projection_with(Some((key, InstancePhase::Degraded)));
        match self.commit_directory_projection(projection) {
            Ok(()) => {
                if let Some(slot) = self.instances.get_mut(key) {
                    slot.phase = InstancePhase::Degraded;
                }
            }
            Err(error) => {
                self.directory_error = Some(error);
            }
        }
    }
}

fn replay_events(
    runner: &mut dyn RunnerDriver,
    recovery: &crate::process::ProcessRecovery,
) -> Result<(), AppHostError> {
    for event in recovery.replay_events() {
        runner.process_event(&event).map_err(AppHostError::Runner)?;
    }
    Ok(())
}

fn read_replay_state(
    runner: &mut dyn RunnerDriver,
    package: &AppPackage,
) -> Result<(Vec<u8>, Registry, Node), AppHostError> {
    let state_bytes = match runner.state() {
        Ok(bytes) => bytes,
        Err(error) => {
            drop(runner.start_transaction_failed());
            return Err(AppHostError::Runner(error));
        }
    };
    let registry = (package.registry)();
    match decode_node(&state_bytes, &registry) {
        Ok(node) => Ok((state_bytes, registry, node)),
        Err(source) => {
            drop(runner.start_transaction_failed());
            Err(AppHostError::InvalidStateEncoding(source))
        }
    }
}

/// One failed initialization attempt and whether its tip-0 registration had
/// already completed.
struct StartFailure {
    error: AppHostError,
    registered: bool,
}

impl StartFailure {
    const fn unregistered(error: AppHostError) -> Self {
        Self {
            error,
            registered: false,
        }
    }
}
