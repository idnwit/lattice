//! Complete minimal desktop shell frame projection.

use crate::add_worker::AddWorkerFrame;
use crate::frame::{ExtensionFragment, TitleBarFrame, WorkerRailEntry, WorkspaceFrame};
use crate::project_create::ProjectCreateFrame;
use crate::projects::ProjectTree;

/// Complete minimal desktop shell frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellFrame {
    title_bar: TitleBarFrame,
    workers: Vec<WorkerRailEntry>,
    worker_panel: Vec<ExtensionFragment>,
    workspace: WorkspaceFrame,
    tools_panel: Vec<ExtensionFragment>,
    status_bar: Vec<ExtensionFragment>,
    add_worker: AddWorkerFrame,
    projects: ProjectTree,
    projects_confirmed: bool,
    project_create: ProjectCreateFrame,
}

/// Construction input of one [`ShellFrame`].
pub(crate) struct ShellFrameParts {
    pub(crate) title_bar: TitleBarFrame,
    pub(crate) workers: Vec<WorkerRailEntry>,
    pub(crate) worker_panel: Vec<ExtensionFragment>,
    pub(crate) workspace: WorkspaceFrame,
    pub(crate) tools_panel: Vec<ExtensionFragment>,
    pub(crate) status_bar: Vec<ExtensionFragment>,
    pub(crate) add_worker: AddWorkerFrame,
    pub(crate) projects: ProjectTree,
    pub(crate) projects_confirmed: bool,
    pub(crate) project_create: ProjectCreateFrame,
}

impl ShellFrame {
    pub(crate) fn new(parts: ShellFrameParts) -> Self {
        Self {
            title_bar: parts.title_bar,
            workers: parts.workers,
            worker_panel: parts.worker_panel,
            workspace: parts.workspace,
            tools_panel: parts.tools_panel,
            status_bar: parts.status_bar,
            add_worker: parts.add_worker,
            projects: parts.projects,
            projects_confirmed: parts.projects_confirmed,
            project_create: parts.project_create,
        }
    }

    /// Title-bar projection.
    pub fn title_bar(&self) -> &TitleBarFrame {
        &self.title_bar
    }

    /// Ordered worker-rail entries.
    pub fn workers(&self) -> &[WorkerRailEntry] {
        &self.workers
    }

    /// Eligible worker-panel fragments.
    pub fn worker_panel(&self) -> &[ExtensionFragment] {
        &self.worker_panel
    }

    /// Active workspace projection.
    pub fn workspace(&self) -> &WorkspaceFrame {
        &self.workspace
    }

    /// Eligible tools-panel fragments.
    pub fn tools_panel(&self) -> &[ExtensionFragment] {
        &self.tools_panel
    }

    /// Eligible status-bar fragments.
    pub fn status_bar(&self) -> &[ExtensionFragment] {
        &self.status_bar
    }

    /// Add-worker surface projection.
    pub fn add_worker(&self) -> &AddWorkerFrame {
        &self.add_worker
    }

    /// Confirmed project and session tree of the active worker (PS-1..PS-7).
    pub fn projects(&self) -> &ProjectTree {
        &self.projects
    }

    /// Whether the active worker's `/projects` replica is confirmed.
    pub fn projects_confirmed(&self) -> bool {
        self.projects_confirmed
    }

    /// Create-project surface projection.
    pub fn project_create(&self) -> &ProjectCreateFrame {
        &self.project_create
    }
}
