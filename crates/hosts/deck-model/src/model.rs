use std::collections::BTreeMap;

use lattice_view_tree::{DiffPlan, TreeDecode, ViewTree, decode_tree};
use lattice_workspace::InstanceId;

use crate::add_worker::{AddWorkerDialogFrame, AddWorkerFrame, AddWorkerResultFrame};
use crate::error::DeckModelError;
use crate::extract::{ProjectData, WorkspaceData};
use crate::frame::{
    ExtensionFragment, PlacementContent, PlacementFrame, SessionFrame, ShellFrame, TabFrame,
    TitleBarFrame, WorkerRailEntry, WorkspaceFrame,
};
use crate::link::LinkState;
use crate::notice::{InputNotice, NoticeKind};
use crate::surface::{declares, fragment_has_content, project_surface, valid_fragment};
use crate::types::{FocusContext, InstanceRecord, ShellSurface, WorkerConfig, WorkerId};

mod env;
mod host;
mod ingest;
mod query;
mod route;
mod viewer;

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
    /// Malformed input was discarded without mutating the prior rendering state.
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
    focus: FocusContext,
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
            focus: FocusContext::default(),
        }
    }

    /// Folds one not-delivered input or intent into the instance notice.
    fn record_notice(&mut self, instance: &InstanceId, kind: NoticeKind, label: String) {
        match self.notices.get_mut(instance) {
            Some(notice) => notice.record(kind, label),
            None => {
                self.notices
                    .insert(instance.clone(), InputNotice::new(kind, label));
            }
        }
    }
}

/// Device-local add-worker surface state.
///
/// The model stores only presentation facts: whether the surface is open and
/// which host-supplied opaque error code or result data it carries. It never
/// parses a pairing payload, never validates, and never invents copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AddWorkerState {
    /// No surface.
    #[default]
    Closed,
    /// Paste dialog open, optionally carrying one host-supplied stable error
    /// code of the last submission.
    Dialog {
        /// Opaque stable validation or config error code.
        error: Option<&'static str>,
    },
    /// Result surface of one pinned worker, carrying host-supplied
    /// presentation data only.
    Result {
        /// Pinned worker identity, for correlation with its rail entry.
        worker: WorkerId,
        /// Pinned worker display title.
        worker_title: String,
        /// Deck payload presentation text (AW-12, AW-14).
        deck_payload: String,
    },
}

impl AddWorkerState {
    fn frame(&self, pending: bool) -> AddWorkerFrame {
        match self {
            Self::Closed => AddWorkerFrame::Closed,
            Self::Dialog { error } => {
                AddWorkerFrame::Dialog(AddWorkerDialogFrame::new(*error, pending))
            }
            Self::Result {
                worker,
                worker_title,
                deck_payload,
            } => AddWorkerFrame::Result(AddWorkerResultFrame::new(
                worker.clone(),
                worker_title.clone(),
                deck_payload.clone(),
            )),
        }
    }
}

/// Sans-IO deck shell model.
#[derive(Clone, Debug, Default)]
pub struct DeckModel {
    workers: BTreeMap<WorkerId, WorkerModel>,
    active_worker: Option<WorkerId>,
    add_worker: AddWorkerState,
    /// In-flight add-worker submission; survives close and reopen (AW-19..21).
    add_worker_pending: bool,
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
    /// Accepted trees replace the reconciliation baseline. Incompatible trees
    /// clear it. Malformed trees are discarded without mutating any rendering state.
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
                // Like an accepted tree, a gated tree proves a working viewer.
                viewer.unavailable = false;
                Ok(ViewTreeApply::Incompatible { vocabulary_version })
            }
            TreeDecode::Malformed(_) => Ok(ViewTreeApply::Malformed),
        }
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
        ShellFrame::new(
            TitleBarFrame::new(title, link),
            workers,
            worker_panel,
            workspace,
            tools,
            status,
            self.add_worker.frame(self.add_worker_pending),
        )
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

    fn workspace_frame(&self) -> WorkspaceFrame {
        let Some(worker) = self.active() else {
            return WorkspaceFrame::default();
        };
        let sessions = worker
            .workspace
            .sessions
            .iter()
            .map(|session| {
                SessionFrame::new(
                    session.id.clone(),
                    session.title.clone(),
                    session
                        .tabs
                        .iter()
                        .map(|tab| {
                            TabFrame::new(
                                tab.id.clone(),
                                tab.title.clone(),
                                tab.placements
                                    .iter()
                                    .map(|placement| {
                                        PlacementFrame::new(
                                            placement.id.clone(),
                                            placement.instance.clone(),
                                            placement_content(worker, &placement.instance),
                                            worker.notices.get(&placement.instance).cloned(),
                                            worker.focus.placement() == Some(placement.id.as_str()),
                                            worker.config.link().clone(),
                                        )
                                    })
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        WorkspaceFrame::new(sessions)
    }

    fn fragments(&self, surface: ShellSurface) -> Vec<ExtensionFragment> {
        let Some(worker) = self.active() else {
            return Vec::new();
        };
        let mut fragments: Vec<ExtensionFragment> = worker
            .directory
            .iter()
            .filter(|(instance, record)| worker.eligible(instance, record))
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

fn placement_content(worker: &WorkerModel, instance: &InstanceId) -> PlacementContent {
    let Some(record) = worker.directory.get(instance) else {
        return PlacementContent::AbsentInstance;
    };
    let viewer = worker.viewers.get(instance);
    let incompatible = viewer.and_then(|viewer| viewer.incompatible);
    // An incompatible tree cleared the baseline (VE-20), so no nodes remain.
    let nodes = viewer
        .and_then(|viewer| viewer.baseline.as_ref())
        .and_then(|tree| project_surface(tree, ShellSurface::Main).ok())
        .filter(|nodes| fragment_has_content(nodes));
    if record.phase() == crate::types::InstancePhase::Failed {
        return PlacementContent::FailedInstance {
            app: record.app().to_owned(),
            nodes: nodes.unwrap_or_default(),
            incompatible,
        };
    }
    if viewer.is_some_and(|viewer| viewer.unavailable) {
        return PlacementContent::Unavailable {
            app: record.app().to_owned(),
        };
    }
    if let Some(vocabulary_version) = incompatible {
        return PlacementContent::Incompatible { vocabulary_version };
    }
    match nodes {
        Some(nodes) => PlacementContent::Ready {
            app: record.app().to_owned(),
            nodes,
        },
        None => PlacementContent::Empty,
    }
}
