//! Complete minimal desktop shell frame projection.

use std::collections::BTreeMap;

use crate::add_worker::AddWorkerFrame;
use crate::app_picker::AppPickerFrame;
use crate::context_actions::{DestructiveConfirmFrame, RenameFrame};
use crate::frame::{ExtensionFragment, TitleBarFrame, WorkerRailEntry, WorkspaceFrame};
use crate::project_create::ProjectCreateFrame;
use crate::projects::ProjectTree;
use crate::session_create::SessionCreateFrame;
use crate::window::WindowKey;

/// Complete minimal desktop shell frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellFrame {
    window: WindowKey,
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
    session_creates: BTreeMap<String, SessionCreateFrame>,
    app_picker: AppPickerFrame,
    rename: RenameFrame,
    destructive_confirm: DestructiveConfirmFrame,
}

/// Construction input of one [`ShellFrame`].
pub(crate) struct ShellFrameParts {
    pub(crate) window: WindowKey,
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
    pub(crate) session_creates: BTreeMap<String, SessionCreateFrame>,
    pub(crate) app_picker: AppPickerFrame,
    pub(crate) rename: RenameFrame,
    pub(crate) destructive_confirm: DestructiveConfirmFrame,
}

impl ShellFrame {
    pub(crate) fn new(parts: ShellFrameParts) -> Self {
        Self {
            window: parts.window,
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
            session_creates: parts.session_creates,
            app_picker: parts.app_picker,
            rename: parts.rename,
            destructive_confirm: parts.destructive_confirm,
        }
    }

    /// Takes the dialogs off a frame whose window did not open them (WN-24);
    /// the dialogs of the main window never show in a detached one (WN-4).
    pub(crate) fn hide_dialogs(&mut self, owns_dialogs: bool) {
        if !owns_dialogs {
            self.app_picker = AppPickerFrame::Closed;
            self.rename = RenameFrame::Closed;
            self.destructive_confirm = DestructiveConfirmFrame::Closed;
        }
        if self.window != WindowKey::Main {
            self.add_worker = AddWorkerFrame::Closed;
            self.project_create = ProjectCreateFrame::Closed;
        }
    }

    /// The window this frame is for.
    pub fn window(&self) -> &WindowKey {
        &self.window
    }

    /// OS title of a detached window (WN-6); the main window has none here.
    pub fn window_title(&self) -> Option<String> {
        let session = self.workspace.selected_session()?;
        let content = match &self.window {
            WindowKey::Main => return None,
            WindowKey::Session { .. } => session.title(),
            WindowKey::Tab { .. } => self.workspace.active_tab()?.title(),
        };
        Some(format!("{content} — {}", self.title_bar.worker_title()))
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

    /// Device-local session-create state of one project row of the active
    /// worker (PS-41..PS-49).
    pub fn session_create(&self, project_id: &str) -> SessionCreateFrame {
        self.session_creates
            .get(project_id)
            .cloned()
            .unwrap_or_default()
    }

    /// App-picker surface projection.
    pub fn app_picker(&self) -> &AppPickerFrame {
        &self.app_picker
    }

    /// Rename-prompt surface projection (PSA-5..PSA-11).
    pub fn rename(&self) -> &RenameFrame {
        &self.rename
    }

    /// Destructive-confirmation surface projection (PSA-12..PSA-16).
    pub fn destructive_confirm(&self) -> &DestructiveConfirmFrame {
        &self.destructive_confirm
    }
}
