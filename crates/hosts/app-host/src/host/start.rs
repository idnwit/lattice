//! Runner initialization transaction mediation.

use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Node, Registry, decode_node};
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::package::AppPackage;
use crate::slot::{InstanceShape, InstanceSlot, StartedRunner};

use super::AppHost;

impl AppHost {
    pub(super) fn insert_starting_slot(
        &mut self,
        package: &AppPackage,
        key: &str,
        shape: InstanceShape,
        incarnation: u64,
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
        let mut runner = package
            .runner_factory
            .instantiate_runner()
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

    fn register_instance_stream(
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

    /// Runs the initialization transaction, retrying with a fresh component
    /// after each guest-class failure while the consecutive failure budget
    /// lasts (WH-7, WH-26). Host-side engine, contract, and owner failures
    /// are never retried: they are host bugs, not guest failures. Any failure
    /// after tip-0 registration is host-side (WH-43).
    pub(super) fn run_initialization_attempts(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
        key: &str,
    ) -> Result<(), AppHostError> {
        loop {
            match self.initialize_instance(iid, package, incarnation) {
                Ok(started) => return self.finish_successful_start(iid, key, started),
                Err(StartFailure {
                    error,
                    registered: true,
                }) => return self.fail_registered_start(iid, key, error),
                Err(StartFailure { error, .. }) => {
                    if error.charges_runner_failure() {
                        if let Some(slot) = self.instances.get_mut(key) {
                            slot.failure_count = slot.failure_count.saturating_add(1);
                        }
                        let exhausted = self.instances.get(key).is_some_and(|slot| {
                            slot.failure_count >= MAX_CONSECUTIVE_RUNNER_FAILURES
                        });
                        if !exhausted {
                            continue;
                        }
                    } else {
                        self.host_error = Some(error.clone());
                    }
                    return self.fail_start(key, error);
                }
            }
        }
    }

    fn fail_start(&mut self, key: &str, error: AppHostError) -> Result<(), AppHostError> {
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
    fn fail_registered_start(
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
    fn finish_successful_start(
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
