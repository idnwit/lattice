//! Focus composition queries: render scope, eligibility, and the viewer
//! attachment table.

use lattice_workspace::InstanceId;

use super::{DeckModel, WorkerModel};
use crate::surface::eligible;
use crate::types::{InstanceMode, InstanceRecord, RenderScope, WorkerId};

impl WorkerModel {
    /// Project of the selected session: a session binds exactly one project
    /// and everything inside it inherits that binding (FU-20), so project
    /// focus exists even when no instance does.
    fn focused_project(&self) -> Option<InstanceId> {
        InstanceId::new(&self.selected()?.project)
    }

    /// Whether this worker's focus context makes `instance` eligible (FC-15).
    ///
    /// While settings is active the focus context is suppressed (FU-3): only
    /// `worker`-mode instances stay eligible, as if nothing were focused.
    pub(super) fn eligible(
        &self,
        instance: &InstanceId,
        record: &InstanceRecord,
        settings_active: bool,
    ) -> bool {
        if settings_active {
            return eligible(instance, record, None, None);
        }
        eligible(
            instance,
            record,
            self.selection.focus.instance(),
            self.focused_project().as_ref(),
        )
    }

    fn placed(&self, instance: &InstanceId) -> bool {
        self.workspace
            .sessions
            .iter()
            .flat_map(|session| &session.tabs)
            .flat_map(|tab| &tab.placements)
            .any(|placement| &placement.instance == instance)
    }
}

impl DeckModel {
    /// The `RenderEnv` facts of one instance besides its identity (FC-9).
    ///
    /// `None` for an unknown worker or an instance absent from its directory.
    pub fn render_scope(&self, worker: &WorkerId, instance: &InstanceId) -> Option<RenderScope> {
        let worker = self.workers.get(worker)?;
        let record = worker.directory.get(instance)?;
        let (focused_instance, focused_project) = if self.settings_active {
            // FU-3: the focus context is absent while settings is active.
            (None, None)
        } else {
            (
                worker.selection.focus.instance().cloned(),
                worker.focused_project(),
            )
        };
        Some(RenderScope::new(
            record.project().cloned(),
            focused_instance,
            focused_project,
        ))
    }

    /// Whether this deck needs a viewer attachment for one instance.
    ///
    /// A placement needs its main-surface viewer. Without one, only the
    /// extension-only table of ID-14 applies: a live `worker` or `project`
    /// instance that declares extension points (ID-17 ends it otherwise).
    pub fn needs_viewer(&self, worker: &WorkerId, instance: &InstanceId) -> bool {
        let Some(worker) = self.workers.get(worker) else {
            return false;
        };
        let Some(record) = worker.directory.get(instance) else {
            return false;
        };
        if worker.placed(instance) {
            return true;
        }
        let mode_attaches = matches!(record.mode(), InstanceMode::Worker | InstanceMode::Project);
        let is_stats = record.mode() == InstanceMode::Worker && record.app() == "dev.lattice.stats";
        mode_attaches
            && record.phase().live()
            && (!record.extension_points().is_empty() || is_stats)
    }

    /// Updates the latest host telemetry for one worker (WSTAT-20).
    ///
    /// Returns `true` when the stored telemetry changed.
    pub fn set_worker_telemetry(
        &mut self,
        worker: &WorkerId,
        telemetry: crate::frame::WorkerTelemetry,
    ) -> bool {
        let Some(worker) = self.workers.get_mut(worker) else {
            return false;
        };
        if worker.telemetry == telemetry {
            return false;
        }
        worker.telemetry = telemetry;
        true
    }

    /// Forgets the viewer state of one instance whose viewer the host
    /// detached (ID-38): its baseline and markers, so none of its tree or
    /// fragments is shown. Focus context is unchanged (FC-5).
    pub fn detach_viewer(&mut self, worker: &WorkerId, instance: &InstanceId) {
        if let Some(worker) = self.workers.get_mut(worker) {
            worker.viewers.remove(instance);
        }
    }
}
