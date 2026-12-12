//! Runner initialization transaction mediation.

use lattice_sync_owner::StreamSpec;
use lattice_sync_state::{Node, Registry, decode_node};
use lattice_wasm_runtime::MAX_CONSECUTIVE_RUNNER_FAILURES;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::package::AppPackage;
use crate::slot::{InstanceSlot, StartedRunner};

use super::AppHost;

impl AppHost {
    pub(super) fn insert_starting_slot(&mut self, package: &AppPackage, key: &str) {
        self.instances.insert(
            key.to_owned(),
            InstanceSlot {
                app_id: package.app_id.clone(),
                package_id: package.package_id.clone(),
                schema_registry: package.registry,
                phase: InstancePhase::Starting,
                runner: None,
                committed_state: Vec::new(),
                failure_count: 0,
            },
        );
    }

    pub(super) fn initialize_instance(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
    ) -> Result<StartedRunner, AppHostError> {
        let mut runner = package
            .runner_factory
            .instantiate_runner()
            .map_err(AppHostError::Runner)?;
        runner.init(&[]).map_err(AppHostError::Runner)?;
        let state_bytes = runner.state().map_err(AppHostError::Runner)?;
        let registry = (package.registry)();
        let initial = match decode_node(&state_bytes, &registry) {
            Ok(node) => node,
            Err(source) => {
                runner
                    .start_transaction_failed()
                    .map_err(AppHostError::Runner)?;
                return Err(AppHostError::InvalidStateEncoding(source));
            }
        };
        self.register_instance_stream(iid, incarnation, package.schema_version, initial, registry)
            .map_err(|error| {
                // A conforming driver never fails this hook; dropping the runner still
                // closes the component if a non-conforming test driver does.
                drop(runner.start_transaction_failed());
                AppHostError::Owner(error)
            })?;
        runner
            .start_transaction_succeeded()
            .map_err(AppHostError::Runner)?;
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
    /// are never retried: they are host bugs, not guest failures.
    pub(super) fn run_initialization_attempts(
        &mut self,
        iid: &InstanceId,
        package: &AppPackage,
        incarnation: u64,
        key: &str,
    ) -> Result<(), AppHostError> {
        loop {
            match self.initialize_instance(iid, package, incarnation) {
                Ok(started) => return self.finish_successful_start(key, started),
                Err(error) => {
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

    pub(super) fn finish_successful_start(
        &mut self,
        key: &str,
        started: StartedRunner,
    ) -> Result<(), AppHostError> {
        if let Some(slot) = self.instances.get_mut(key) {
            slot.runner = Some(started.runner);
            slot.committed_state = started.state_bytes;
            slot.failure_count = 0;
        }
        // WH-27: tip-0 registration completed in the initialization
        // transaction. The running projection commits before the slot itself
        // is marked running, so a failed directory commit never leaves the
        // internal slot ahead of the committed directory.
        let projection = self.directory_projection_with(Some((key, InstancePhase::Running)));
        self.commit_directory_projection(projection)
            .map_err(AppHostError::Owner)?;
        if let Some(slot) = self.instances.get_mut(key) {
            slot.phase = InstancePhase::Running;
        }
        Ok(())
    }
}
