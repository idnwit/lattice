//! Directory projection and atomic commit helpers for the app host.

use lattice_sync_state::Node;
use lattice_workspace::INSTANCES_STREAM;

use crate::directory::{InstancePhase, instance_record};
use crate::state_batch::root_set_batch;

use super::AppHost;

impl AppHost {
    pub(super) fn commit_directory(&mut self) -> Result<(), lattice_sync_owner::OwnerError> {
        self.commit_directory_projection(self.directory_projection())
    }

    /// Commits one wholesale directory projection, skipping the apply when the
    /// projection is identical to the already committed directory state.
    ///
    /// A successful commit clears the sticky directory error. A failed commit
    /// records the sticky error and leaves the committed directory unchanged.
    /// Callers that set a slot phase before committing, such as `fail_instance`
    /// and `fail_start` with phase `failed`, keep that phase in host memory
    /// while the committed directory still shows the earlier phase. Only the
    /// `Running` transition of start commits through `directory_projection_with`
    /// first, before the slot receives its runner or committed state. A failed
    /// commit there is a host failure (WH-43): the runner is dropped uncharged,
    /// the instance state stream is removed, and the slot enters `failed`
    /// through `fail_start`, which attempts the `failed` commit in turn.
    pub(super) fn commit_directory_projection(
        &mut self,
        projection: Node,
    ) -> Result<(), lattice_sync_owner::OwnerError> {
        if self.owner.state(INSTANCES_STREAM) == Some(&projection) {
            self.directory_error = None;
            return Ok(());
        }
        let batch = root_set_batch(projection);
        match self.owner.apply(INSTANCES_STREAM, &batch) {
            Ok(()) => {
                self.directory_error = None;
                Ok(())
            }
            Err(error) => {
                self.directory_error = Some(error.clone());
                Err(error)
            }
        }
    }

    fn directory_projection(&self) -> Node {
        self.directory_projection_with(None)
    }

    /// Projects the directory without `iid`, for a removal commit.
    pub(super) fn directory_projection_without(&self, iid: &str) -> Node {
        let entries = self
            .instances
            .iter()
            .filter(|(key, _)| key.as_str() != iid)
            .map(|(key, slot)| {
                (
                    key.clone(),
                    instance_record(&slot.app_id, &slot.package_id, &slot.shape, slot.phase),
                )
            })
            .collect();
        Node::Map(entries)
    }

    /// Projects the directory, optionally as if one slot already carried one
    /// phase. The override lets the host commit a phase transition before the
    /// slot itself is marked, so a failed commit never leaves the internal
    /// slot ahead of the committed directory.
    pub(super) fn directory_projection_with(
        &self,
        phase_override: Option<(&str, InstancePhase)>,
    ) -> Node {
        let entries = self
            .instances
            .iter()
            .map(|(iid, slot)| {
                let phase = match phase_override {
                    Some((key, phase)) if key == iid => phase,
                    _ => slot.phase,
                };
                (
                    iid.clone(),
                    instance_record(&slot.app_id, &slot.package_id, &slot.shape, phase),
                )
            })
            .collect();
        Node::Map(entries)
    }
}
