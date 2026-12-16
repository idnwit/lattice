//! Process host configuration, process-event transactions, finish
//! transitions, and daemon-loss failure (PR-54, PR-58, IDR-27, IDR-29,
//! WH-54, WH-55, WH-61).

use std::collections::BTreeMap;
use std::path::PathBuf;

use lattice_sync_state::{Registry, decode_node};
use lattice_wasm_engine::WasmEngineError;
use lattice_wasm_runtime::ProcessEvent;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::AppHostError;
use crate::process::{PaneCloseMode, ProcessRecovery, ProcessRecoverySource};
use crate::reconcile::ProjectId;
use crate::runner::RunnerContext;

use super::AppHost;
use super::commit::state_batch;

/// Outcome of delivering one journal process event to an instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessEventOutcome {
    /// The runner transaction succeeded and any state commit landed.
    Delivered,
    /// The runner returned a guest error with unchanged state; nothing
    /// committed and the runner stays live (WH-55, WH-13).
    Rejected,
    /// No live running or degraded runner accepted the event.
    Ignored,
    /// The transaction failed and followed runner failure policy.
    Failed,
}

impl AppHost {
    /// Installs retained process journal snapshots used at start/restore.
    pub fn set_process_recoveries(&mut self, recoveries: BTreeMap<String, ProcessRecovery>) {
        self.process_recoveries = recoveries;
    }

    /// Installs the project folder paths new pane instances use as cwd.
    pub fn set_project_folders(&mut self, folders: BTreeMap<String, String>) {
        self.project_folders = folders;
    }

    /// Records one project's canonical folder for new instance contexts.
    pub fn set_project_folder(&mut self, project: &ProjectId, folder: String) {
        self.project_folders
            .insert(project.as_str().to_owned(), folder);
    }

    /// Installs the platform-owned worker-mode scratch root.
    pub fn set_worker_scratch_root(&mut self, root: PathBuf) {
        self.worker_scratch_root = Some(root);
    }

    /// Installs the fresh daemon journal recovery source.
    pub fn set_process_recovery_source(&mut self, source: Box<dyn ProcessRecoverySource>) {
        self.recovery_source = Some(source);
    }

    /// Whether `iid` is a process-using instance.
    pub fn pane_instance_uses_process(&self, iid: &str) -> bool {
        self.instances
            .get(iid)
            .is_some_and(|slot| slot.process_using)
    }

    /// The instance ids of live process-using instances needing journal
    /// subscriptions.
    pub fn process_instance_iids(&self) -> Vec<String> {
        self.instances
            .iter()
            .filter(|(_, slot)| {
                slot.process_using
                    && matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
                    && slot.runner.as_ref().is_some_and(|runner| !runner.is_dead())
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Drains closing process-using instances awaiting daemon close/wait/drop.
    pub fn take_pending_proc_closes(&mut self) -> Vec<(InstanceId, PaneCloseMode)> {
        self.pending_proc_closes
            .drain(..)
            .filter_map(|(iid, mode)| InstanceId::new(&iid).map(|id| (id, mode)))
            .collect()
    }

    /// Requeues the daemon close for an instance whose worker close failed.
    pub fn requeue_proc_close(&mut self, iid: &InstanceId) {
        if let Some(slot) = self.instances.get(iid.as_str())
            && slot.process_using
        {
            let mode = slot.closing_mode.unwrap_or(PaneCloseMode::Close);
            self.pending_proc_closes
                .push_back((iid.as_str().to_owned(), mode));
        }
    }

    /// Drains removed instance ids whose placements await pruning.
    pub fn take_pending_placement_prunes(&mut self) -> Vec<InstanceId> {
        let pending = std::mem::take(&mut self.pending_placement_prunes);
        pending
            .into_iter()
            .filter_map(|iid| InstanceId::new(&iid))
            .collect()
    }

    /// Requeues a failed placement pruning for a later pump retry.
    pub fn requeue_placement_prune(&mut self, iid: InstanceId) {
        self.pending_placement_prunes
            .insert(iid.as_str().to_owned());
    }

    /// Marks every process-using instance `failed` on unrecoverable daemon
    /// connection loss, without auto-respawning or retrying (IDR-27, LD-29).
    pub fn mark_process_daemon_lost(&mut self) {
        let process_iids: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, slot)| slot.process_using)
            .map(|(key, _)| key.clone())
            .collect();
        for key in process_iids {
            if let Some(slot) = self.instances.get_mut(&key) {
                slot.runner = None;
                if slot.phase != InstancePhase::Closing {
                    slot.phase = InstancePhase::Failed;
                }
            }
        }
        if let Err(error) = self.commit_directory() {
            self.directory_error = Some(error);
        }
    }

    /// Builds the per-instance runner factory context for `iid`.
    pub(super) fn runner_context<'a>(
        &'a self,
        iid: &'a InstanceId,
        key: &str,
        recovery: Option<&'a ProcessRecovery>,
    ) -> RunnerContext<'a> {
        let slot = self.instances.get(key);
        let project = slot.and_then(|slot| slot.shape.project.as_ref());
        let project_root = project.and_then(|project| {
            self.project_folders
                .get(project.as_str())
                .map(String::as_str)
        });
        let cwd = match project {
            Some(project) => self.project_folders.get(project.as_str()).cloned(),
            None => {
                let root = self
                    .worker_scratch_root
                    .clone()
                    .unwrap_or_else(std::env::temp_dir);
                let path = root.join(key);
                std::fs::create_dir_all(&path)
                    .ok()
                    .map(|()| path.to_string_lossy().into_owned())
            }
        };
        RunnerContext {
            iid,
            project,
            project_root,
            cwd,
            recovery,
        }
    }

    /// Consumes a committed process `finish` marker and transitions the
    /// instance to `closing` with a pending daemon close/wait/drop (PR-58,
    /// WSPC-43). A failed transition retains the finish request for retry.
    pub(super) fn check_runner_finish(&mut self, iid: &InstanceId) {
        let finish = match self
            .instances
            .get_mut(iid.as_str())
            .and_then(|slot| slot.runner.as_mut())
        {
            Some(runner) => runner.take_finish_committed(),
            None => false,
        };
        if finish {
            if let Some(slot) = self.instances.get_mut(iid.as_str()) {
                slot.finish_requested = true;
            }
            self.advance_finish(iid);
        }
    }

    /// Retries every retained finish transition whose store write or
    /// directory commit failed earlier (WH-57, PR-58).
    pub fn retry_pending_finishes(&mut self) {
        let pending: Vec<String> = self
            .instances
            .iter()
            .filter(|(_, slot)| slot.finish_requested && slot.phase != InstancePhase::Closing)
            .map(|(key, _)| key.clone())
            .collect();
        for key in pending {
            if let Some(iid) = InstanceId::new(&key) {
                self.advance_finish(&iid);
            }
        }
    }

    fn advance_finish(&mut self, iid: &InstanceId) {
        let key = iid.as_str();
        let Some(slot) = self.instances.get(key) else {
            return;
        };
        if !slot.finish_requested || slot.phase == InstancePhase::Closing {
            return;
        }
        if let Err(error) = self.remove_pane_fact(iid) {
            self.host_error = Some(error);
            return;
        }
        if let Err(error) = self.mark_closing(iid) {
            self.host_error = Some(AppHostError::Owner(error));
            return;
        }
        let process_using = if let Some(slot) = self.instances.get_mut(key) {
            slot.finish_requested = false;
            slot.closing_mode = Some(PaneCloseMode::Close);
            slot.process_using
        } else {
            false
        };
        if process_using {
            self.pending_proc_closes
                .push_back((key.to_owned(), PaneCloseMode::Close));
        }
    }

    /// Delivers one process event to the instance runner as a process-event
    /// transaction (WH-55, WH-61).
    pub fn handle_process_event(&mut self, iid: &str, event: &ProcessEvent) -> ProcessEventOutcome {
        let deliverable = self.instances.get(iid).is_some_and(|slot| {
            matches!(slot.phase, InstancePhase::Running | InstancePhase::Degraded)
                && slot.runner.as_ref().is_some_and(|runner| !runner.is_dead())
        });
        if !deliverable {
            return ProcessEventOutcome::Ignored;
        }
        let result = match self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
        {
            Some(runner) => runner.process_event(event),
            None => return ProcessEventOutcome::Ignored,
        };
        match result {
            Ok(()) => self.finish_process_event(iid),
            Err(WasmEngineError::AppError(message))
                if lattice_wasm_runtime::validate_guest_error(&message).is_ok() =>
            {
                self.process_event_app_error(iid)
            }
            Err(error) => {
                self.fail_instance(iid, error.failure_class().is_some());
                ProcessEventOutcome::Failed
            }
        }
    }

    /// WH-55, WH-13, WH-38: a valid guest error still reads and validates
    /// state once; unchanged state aborts the boundary with no charge, while
    /// post-error mutation fails as invalid encoding.
    fn process_event_app_error(&mut self, iid: &str) -> ProcessEventOutcome {
        let state_bytes = match self.read_process_state(iid) {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                let charge = error.failure_class().is_some();
                self.host_error = Some(AppHostError::Runner(error));
                self.fail_instance(iid, charge);
                return ProcessEventOutcome::Failed;
            }
            None => return ProcessEventOutcome::Ignored,
        };
        let Some(registry) = self.instance_registry(iid) else {
            self.abort_process_boundary(iid);
            self.fail_instance(iid, false);
            return ProcessEventOutcome::Failed;
        };
        if decode_node(&state_bytes, &registry).is_err() {
            self.host_error = Some(AppHostError::InvalidStateDelta);
            self.abort_process_boundary(iid);
            self.fail_instance(iid, true);
            return ProcessEventOutcome::Failed;
        }
        let unchanged = self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.committed_state == state_bytes);
        if !unchanged {
            self.host_error = Some(AppHostError::InvalidStateDelta);
            self.abort_process_boundary(iid);
            self.fail_instance(iid, true);
            return ProcessEventOutcome::Failed;
        }
        self.abort_process_boundary(iid);
        ProcessEventOutcome::Rejected
    }

    fn finish_process_event(&mut self, iid: &str) -> ProcessEventOutcome {
        let state_bytes = match self.read_process_state(iid) {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                self.fail_instance(iid, error.failure_class().is_some());
                return ProcessEventOutcome::Failed;
            }
            None => return ProcessEventOutcome::Ignored,
        };
        let Some(registry) = self.instance_registry(iid) else {
            self.fail_instance(iid, false);
            return ProcessEventOutcome::Failed;
        };
        let node = match decode_node(&state_bytes, &registry) {
            Ok(node) => node,
            Err(_) => {
                self.abort_process_boundary(iid);
                self.fail_instance(iid, true);
                return ProcessEventOutcome::Failed;
            }
        };
        let changed = self
            .instances
            .get(iid)
            .is_some_and(|slot| slot.committed_state != state_bytes);
        if changed
            && let Err(outcome) = self.apply_process_state(iid, &state_bytes, node, &registry)
        {
            return outcome;
        }
        self.close_process_boundary(iid)
    }

    fn read_process_state(&mut self, iid: &str) -> Option<Result<Vec<u8>, WasmEngineError>> {
        self.instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.state())
    }

    fn apply_process_state(
        &mut self,
        iid: &str,
        state_bytes: &[u8],
        node: lattice_sync_state::Node,
        registry: &Registry,
    ) -> Result<(), ProcessEventOutcome> {
        let delta = match self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.state_delta())
        {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error));
                self.fail_instance(iid, true);
                return Err(ProcessEventOutcome::Failed);
            }
            None => return Err(ProcessEventOutcome::Ignored),
        };
        let committed = self
            .instances
            .get(iid)
            .map(|slot| slot.committed_state.clone())
            .unwrap_or_default();
        let batch = match state_batch(&committed, state_bytes, node, &delta, registry) {
            Ok(batch) => batch,
            Err(error) => {
                self.abort_process_boundary(iid);
                self.host_error = Some(error);
                self.fail_instance(iid, true);
                return Err(ProcessEventOutcome::Failed);
            }
        };
        if self.apply_state_batch(iid, batch, state_bytes) {
            Ok(())
        } else {
            Err(ProcessEventOutcome::Failed)
        }
    }

    fn close_process_boundary(&mut self, iid: &str) -> ProcessEventOutcome {
        let boundary = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.finish_process_event_transaction());
        match boundary {
            Some(Ok(())) => {
                self.valid_transaction_succeeded(iid);
                if let Some(valid) = InstanceId::new(iid) {
                    self.check_runner_finish(&valid);
                }
                ProcessEventOutcome::Delivered
            }
            Some(Err(error)) => {
                self.host_error = Some(AppHostError::Runner(error.clone()));
                self.fail_instance(iid, error.failure_class().is_some());
                ProcessEventOutcome::Failed
            }
            None => ProcessEventOutcome::Ignored,
        }
    }

    fn apply_state_batch(
        &mut self,
        iid: &str,
        batch: lattice_sync_state::Batch,
        bytes: &[u8],
    ) -> bool {
        let Some(valid) = InstanceId::new(iid) else {
            self.abort_process_boundary(iid);
            return false;
        };
        let stream = instance_state_stream_name(&valid);
        if let Err(error) = self.owner.apply(&stream, &batch) {
            self.host_error = Some(AppHostError::Owner(error));
            self.abort_process_boundary(iid);
            return false;
        }
        if let Some(slot) = self.instances.get_mut(iid) {
            slot.committed_state = bytes.to_vec();
        }
        true
    }

    pub(super) fn instance_registry(&self, iid: &str) -> Option<Registry> {
        let slot = self.instances.get(iid)?;
        let package = slot.package.as_ref()?;
        Some((package.registry)())
    }

    fn abort_process_boundary(&mut self, iid: &str) {
        let result = self
            .instances
            .get_mut(iid)
            .and_then(|slot| slot.runner.as_mut())
            .map(|runner| runner.abort_process_event_transaction());
        if let Some(Err(error)) = result {
            self.host_error = Some(AppHostError::Runner(error));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use lattice_app_package::InstanceMode;
    use lattice_workspace::InstanceId;

    use super::*;
    use crate::directory::InstancePhase;
    use crate::slot::{InstanceShape, InstanceSlot};

    #[expect(
        clippy::too_many_lines,
        reason = "two slot fixtures cover project-bound and worker-mode contexts"
    )]
    #[test]
    fn runner_context_exposes_project_root_only_for_bound_instances() {
        let mut host = AppHost::new().expect("host");
        let project = ProjectId::new("11111111111111111111111111111111").expect("project");
        host.set_project_folders(BTreeMap::from([(
            project.as_str().to_owned(),
            "/projects/demo".to_owned(),
        )]));
        let iid = InstanceId::new("00000000000000000000000000000001").expect("iid");
        host.instances.insert(
            iid.as_str().to_owned(),
            InstanceSlot {
                app_id: "dev.lattice.fs".to_owned(),
                package_id: "pkg".to_owned(),
                package: None,
                shape: InstanceShape {
                    mode: InstanceMode::Project,
                    project: Some(project.clone()),
                    extension_points: Vec::new(),
                    params: String::new(),
                    reconciled: None,
                },
                incarnation: 1,
                phase: InstancePhase::Starting,
                runner: None,
                committed_state: Vec::new(),
                failure_count: 0,
                process_using: false,
                queries: Vec::new(),
                closing_mode: None,
                finish_requested: false,
            },
        );
        let context = host.runner_context(&iid, iid.as_str(), None);
        assert_eq!(context.project_root, Some("/projects/demo"));
        assert_eq!(context.cwd.as_deref(), Some("/projects/demo"));
        assert_eq!(
            context.project.map(|project| project.as_str()),
            Some(project.as_str())
        );

        host.set_worker_scratch_root(PathBuf::from("/dev/null/lattice-test-scratch"));
        let worker_iid = InstanceId::new("00000000000000000000000000000002").expect("iid");
        host.instances.insert(
            worker_iid.as_str().to_owned(),
            InstanceSlot {
                app_id: "dev.lattice.fs".to_owned(),
                package_id: "pkg".to_owned(),
                package: None,
                shape: InstanceShape::unreconciled_worker(),
                incarnation: 2,
                phase: InstancePhase::Starting,
                runner: None,
                committed_state: Vec::new(),
                failure_count: 0,
                process_using: false,
                queries: Vec::new(),
                closing_mode: None,
                finish_requested: false,
            },
        );
        let context = host.runner_context(&worker_iid, worker_iid.as_str(), None);
        assert_eq!(context.project_root, None);
        assert_eq!(context.project, None);
    }
}
