use std::collections::{BTreeMap, BTreeSet};

use lattice_view_tree::{DiffPlan, TreeDecode, ViewTree, decode_tree};
use lattice_workspace::InstanceId;

use crate::add_worker::AddWorkerFrame;
use crate::app_picker::{AppPickerEntry, AppPickerState};
use crate::context_actions::{
    DestructiveConfirmState, DestructiveTarget, RenameState, RenameTarget,
};
use crate::error::DeckModelError;
use crate::extract::{ProjectData, WorkspaceData};
use crate::frame::{ExtensionFragment, TitleBarFrame, WorkerRailEntry, WorkerTelemetry};
use crate::link::LinkState;
use crate::notice::{InputNotice, NoticeKind};
use crate::project_create::ProjectCreateState;
use crate::projects::{ProjectTree, project_tree};
use crate::session_create::SessionCreateFrame;
use crate::shell_frame::{ShellFrame, ShellFrameParts};
use crate::surface::{declares, project_surface, valid_fragment};
use crate::types::{InstanceRecord, ShellSurface, WorkerConfig, WorkerId};
use crate::window::WindowKey;

mod app_picker;
mod context_actions;
mod env;
mod host;
mod ingest;
mod project_create;
mod query;
mod route;
mod selection;
mod session_create;
mod viewer;
mod windows;
mod workspace;

use selection::Selection;
use viewer::ViewerModel;

/// Result of applying encoded viewer tree bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewTreeApply {
    /// The tree was accepted; `diff` reconciles the prior baseline to it.
    Accepted {
        /// Deterministic reconciliation instructions.
        diff: DiffPlan,
    },
    /// The version was canonically declared but unaccepted; the baseline was cleared.
    Incompatible {
        /// Declared vocabulary version.
        vocabulary_version: u32,
    },
    /// Malformed input was discarded; the rendering baseline stays, and
    /// input stays blocked until the next accepted tree (IE-48).
    Malformed,
}

#[derive(Clone, Debug)]
struct WorkerModel {
    config: WorkerConfig,
    workspace: WorkspaceData,
    projects: BTreeMap<String, ProjectData>,
    projects_confirmed: bool,
    directory: BTreeMap<InstanceId, InstanceRecord>,
    viewers: BTreeMap<InstanceId, ViewerModel>,
    notices: BTreeMap<InstanceId, InputNotice>,
    /// Selection of the main window, or of the window [`DeckModel::in_window`]
    /// put in place.
    selection: Selection,
    /// Device-local session-create state per project id (PS-41..PS-49).
    session_creates: BTreeMap<String, SessionCreateFrame>,
    /// Latest host telemetry from `dev.lattice.stats` (WSTAT-20).
    telemetry: WorkerTelemetry,
}

impl WorkerModel {
    fn new(config: WorkerConfig) -> Self {
        Self {
            config,
            workspace: WorkspaceData::default(),
            projects: BTreeMap::new(),
            projects_confirmed: false,
            directory: BTreeMap::new(),
            viewers: BTreeMap::new(),
            notices: BTreeMap::new(),
            selection: Selection::default(),
            session_creates: BTreeMap::new(),
            telemetry: WorkerTelemetry::empty(),
        }
    }

    /// Folds one not-delivered input or intent into the instance notice.
    fn record_notice(
        &mut self,
        instance: &InstanceId,
        kind: NoticeKind,
        label: String,
        class_token: Option<&'static str>,
    ) {
        match self.notices.get_mut(instance) {
            Some(notice) => notice.record(kind, label, class_token),
            None => {
                self.notices
                    .insert(instance.clone(), InputNotice::new(kind, label, class_token));
            }
        }
    }
}

/// Sans-IO deck shell model.
#[derive(Clone, Debug, Default)]
pub struct DeckModel {
    workers: BTreeMap<WorkerId, WorkerModel>,
    active_worker: Option<WorkerId>,
    add_worker: AddWorkerFrame,
    project_create: ProjectCreateState,
    /// In-flight project creates by target worker; each survives close and reopen.
    project_create_pending: BTreeSet<WorkerId>,
    /// Host-supplied app-picker entries (AP-1..AP-3).
    picker_entries: Vec<AppPickerEntry>,
    /// Device-local app-picker dialog state.
    app_picker: AppPickerState,
    /// In-flight picker creations by worker, with the window that started
    /// each (WN-27); survives close and reopen (AP-19..AP-22).
    app_picker_pending: BTreeMap<WorkerId, WindowKey>,
    /// Device-local rename prompt state.
    rename: RenameState,
    /// In-flight renames by worker and target (PSA-8).
    rename_pending: BTreeSet<(WorkerId, RenameTarget)>,
    /// Device-local destructive confirmation dialog state.
    destructive_confirm: DestructiveConfirmState,
    /// In-flight or awaiting-removal destructive actions by worker and target
    /// (PSA-13..PSA-15).
    destructive_pending: BTreeSet<(WorkerId, DestructiveTarget)>,
    /// Selection of each detached window (WN-18).
    windows: BTreeMap<WindowKey, Selection>,
    /// The window whose selection is in place.
    current_window: WindowKey,
    /// The window that opened the picker, rename, or confirmation dialog.
    dialog_window: WindowKey,
    /// Settings is active, suppressing every worker's focus context (FU-3).
    settings_active: bool,
}

impl DeckModel {
    /// Adds worker chrome metadata or merges it into the existing worker.
    ///
    /// The first worker becomes active. Because the worker id is the identity
    /// key, re-upserting the same id is a metadata update, never an identity
    /// change: workspace, directory, viewer baselines, and focus context are
    /// preserved. A fundamentally different identity is a different key and
    /// therefore a different worker entry.
    pub fn upsert_worker(&mut self, config: WorkerConfig) {
        let id = config.id().clone();
        if self.active_worker.is_none() {
            self.active_worker = Some(id.clone());
        }
        match self.workers.get_mut(&id) {
            Some(worker) => worker.config = config,
            None => {
                self.workers.insert(id, WorkerModel::new(config));
            }
        }
    }

    /// The active worker, when one is selected.
    ///
    /// The first upserted worker becomes active; [`Self::select_worker`]
    /// moves the selection. An empty model has no active worker.
    pub fn active_worker(&self) -> Option<&WorkerId> {
        self.active_worker.as_ref()
    }

    /// Selects `worker` as the active worker without touching any other state.
    ///
    /// Workspace, directory, viewer baselines, notices, and focus context of
    /// every worker survive every selection change.
    ///
    /// # Errors
    ///
    /// [`DeckModelError::UnknownWorker`] when the worker is unknown.
    pub fn select_worker(&mut self, worker: &WorkerId) -> Result<(), DeckModelError> {
        if !self.workers.contains_key(worker) {
            return Err(DeckModelError::UnknownWorker);
        }
        self.active_worker = Some(worker.clone());
        Ok(())
    }

    /// Replaces one worker's link state without touching any other state.
    ///
    /// Workspace, directory, viewer baselines, and focus context survive every
    /// link transition, including transitions into and out of unusable states.
    pub fn set_link(&mut self, worker: &WorkerId, link: LinkState) -> Result<(), DeckModelError> {
        let worker = self.worker_mut(worker)?;
        worker.config.set_link(link);
        Ok(())
    }

    /// Applies encoded view-tree bytes for one instance through the VE-29 gate.
    ///
    /// Accepted trees replace the reconciliation baseline and clear the input
    /// block. Incompatible trees clear the baseline and block input. Malformed
    /// trees preserve the baseline and block input until the next accepted tree
    /// (IE-48).
    ///
    /// Only instances present in the worker's directory are tracked, so the
    /// viewer map cannot grow from unknown ids. A diff failure is reported and
    /// leaves the baseline untouched.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown worker, an instance absent from the
    /// directory, or a failed reconciliation diff.
    pub fn apply_view_tree(
        &mut self,
        worker: &WorkerId,
        instance: &InstanceId,
        bytes: &[u8],
    ) -> Result<ViewTreeApply, DeckModelError> {
        let worker = self.worker_mut(worker)?;
        if !worker.directory.contains_key(instance) {
            return Err(DeckModelError::UnknownInstance);
        }
        let viewer = worker.viewers.entry(instance.clone()).or_default();
        match decode_tree(bytes) {
            TreeDecode::Accepted(tree) => Ok(ViewTreeApply::Accepted {
                diff: viewer.accept(tree)?,
            }),
            TreeDecode::Incompatible { vocabulary_version } => {
                viewer.baseline = None;
                viewer.incompatible = Some(vocabulary_version);
                viewer.input_blocked = true;
                // Like an accepted tree, a gated tree proves a working viewer.
                viewer.unavailable = false;
                Ok(ViewTreeApply::Incompatible { vocabulary_version })
            }
            TreeDecode::Malformed(_) => {
                viewer.input_blocked = true;
                Ok(ViewTreeApply::Malformed)
            }
        }
    }

    /// Marks the latest rendered tree attempt malformed at the VE-29 gate.
    ///
    /// Preserves the last accepted reconciliation baseline for rendering and
    /// blocks viewer input until the next accepted tree (IE-48).
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown worker or an instance absent from the
    /// worker's directory.
    pub fn apply_malformed_tree(
        &mut self,
        worker: &WorkerId,
        instance: &InstanceId,
    ) -> Result<(), DeckModelError> {
        let worker = self.worker_mut(worker)?;
        if !worker.directory.contains_key(instance) {
            return Err(DeckModelError::UnknownInstance);
        }
        let viewer = worker.viewers.entry(instance.clone()).or_default();
        viewer.input_blocked = true;
        Ok(())
    }

    /// The accepted reconciliation baseline of one active-worker instance.
    pub fn viewer_baseline(&self, instance: &InstanceId) -> Option<&ViewTree> {
        self.active()
            .and_then(|worker| worker.viewers.get(instance))
            .and_then(|viewer| viewer.baseline.as_ref())
    }

    /// Projected nodes of one accepted tree surface on the active worker.
    ///
    /// Unknown `@ext/` surfaces never appear in any returned projection.
    pub fn surface_nodes(
        &self,
        instance: &InstanceId,
        surface: ShellSurface,
    ) -> Option<Vec<lattice_view_tree::ViewNode>> {
        let tree = self.viewer_baseline(instance)?;
        project_surface(tree, surface)
            .ok()
            .filter(|nodes| !nodes.is_empty())
    }

    /// Produces the current minimal desktop shell frame.
    pub fn shell_frame(&self) -> ShellFrame {
        let workers = self
            .workers
            .values()
            .map(|worker| {
                WorkerRailEntry::new(
                    worker.config.id().clone(),
                    worker.config.title().to_owned(),
                    worker.config.link().clone(),
                    self.active_worker.as_ref() == Some(worker.config.id()),
                    worker.telemetry.clone(),
                )
            })
            .collect();
        let title = self
            .active()
            .map(|worker| worker.config.title().to_owned())
            .unwrap_or_default();
        let link = self.active().map(|worker| worker.config.link().clone());
        let workspace = self.workspace_frame();
        let worker_panel = self.fragments(ShellSurface::WorkerPanel);
        let tools = self.fragments(ShellSurface::Tools);
        let status = self.fragments(ShellSurface::StatusBar);
        let (projects, projects_confirmed, session_creates) = match self.active() {
            Some(worker) => (
                project_tree(&worker.projects, &worker.workspace),
                worker.projects_confirmed,
                worker.session_creates.clone(),
            ),
            None => (ProjectTree::default(), false, BTreeMap::new()),
        };
        ShellFrame::new(ShellFrameParts {
            window: self.current_window.clone(),
            title_bar: TitleBarFrame::new(title, link),
            workers,
            worker_panel,
            workspace,
            tools_panel: tools,
            status_bar: status,
            add_worker: self.add_worker.clone(),
            projects,
            projects_confirmed,
            project_create: self.project_create.frame(&self.project_create_pending),
            session_creates,
            app_picker: self
                .app_picker
                .frame(&self.app_picker_pending, &self.picker_entries),
            rename: self.rename.frame(&self.rename_pending),
            destructive_confirm: self.destructive_confirm.frame(&self.destructive_pending),
        })
    }

    #[cfg(test)]
    pub(crate) fn tracked_viewers(&self) -> usize {
        self.workers.values().map(|w| w.viewers.len()).sum()
    }

    #[cfg(test)]
    pub(crate) fn tracked_notices(&self) -> usize {
        self.workers.values().map(|w| w.notices.len()).sum()
    }

    fn worker_mut(&mut self, id: &WorkerId) -> Result<&mut WorkerModel, DeckModelError> {
        self.workers
            .get_mut(id)
            .ok_or(DeckModelError::UnknownWorker)
    }

    fn active(&self) -> Option<&WorkerModel> {
        self.active_worker
            .as_ref()
            .and_then(|id| self.workers.get(id))
    }

    fn active_mut(&mut self) -> Option<&mut WorkerModel> {
        let id = self.active_worker.clone()?;
        self.workers.get_mut(&id)
    }

    fn fragments(&self, surface: ShellSurface) -> Vec<ExtensionFragment> {
        let Some(worker) = self.active() else {
            return Vec::new();
        };
        let mut fragments: Vec<ExtensionFragment> = worker
            .directory
            .iter()
            .filter(|(instance, record)| worker.eligible(instance, record, self.settings_active))
            .filter(|(_, record)| declares(record, surface))
            .filter_map(|(instance, record)| {
                let nodes = self.surface_nodes(instance, surface)?;
                valid_fragment(nodes, surface).map(|nodes| {
                    ExtensionFragment::new(
                        instance.clone(),
                        record.app().to_owned(),
                        nodes,
                        worker.notices.get(instance).cloned(),
                    )
                })
            })
            .collect();
        // EX-36: app id, then instance id. The directory already iterates in
        // instance-id order and the sort is stable.
        fragments.sort_by(|a, b| a.app().as_bytes().cmp(b.app().as_bytes()));
        fragments
    }
}
