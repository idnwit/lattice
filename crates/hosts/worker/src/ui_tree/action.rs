//! Tree actions (02-sync.md › Shared UI state, rule 12).

use super::{Layout, SessionId, TabId, WorkspaceId};

/// A tree action (02-sync.md › Shared UI state, rule 12). Moves take the index in the target
/// list as it is without the moved item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `workspace.create`: appends a workspace.
    WorkspaceCreate {
        /// The new name; not blank.
        name: String,
        /// Folder path on the worker; not blank.
        folder: String,
    },
    /// `workspace.rename`.
    WorkspaceRename {
        /// The workspace.
        workspace: WorkspaceId,
        /// The new name; not blank.
        name: String,
    },
    /// `workspace.delete`: removes an empty workspace (02-sync.md, rule 13).
    WorkspaceDelete {
        /// The workspace.
        workspace: WorkspaceId,
    },
    /// `session.create`: appends a session to a workspace.
    SessionCreate {
        /// The workspace.
        workspace: WorkspaceId,
        /// The new name; not blank.
        name: String,
    },
    /// `session.rename`.
    SessionRename {
        /// The session.
        session: SessionId,
        /// The new name; not blank.
        name: String,
    },
    /// `session.close`: removes an empty session (02-sync.md, rule 13).
    SessionClose {
        /// The session.
        session: SessionId,
    },
    /// `session.move`: to `index` in `workspace`.
    SessionMove {
        /// The session.
        session: SessionId,
        /// The workspace.
        workspace: WorkspaceId,
        /// Index in the target list, without the moved item.
        index: usize,
    },
    /// `tab.create`: appends a tab to a session.
    TabCreate {
        /// The session.
        session: SessionId,
        /// The new name; not blank.
        name: String,
        /// The layout; its slots name running instances.
        layout: Layout,
    },
    /// `tab.rename`.
    TabRename {
        /// The tab.
        tab: TabId,
        /// The new name; not blank.
        name: String,
    },
    /// `tab.close`.
    TabClose {
        /// The tab.
        tab: TabId,
    },
    /// `tab.move`: to `index` in `session`.
    TabMove {
        /// The tab.
        tab: TabId,
        /// The session.
        session: SessionId,
        /// Index in the target list, without the moved item.
        index: usize,
    },
    /// `tab.set_layout`: replaces the tab's layout.
    TabSetLayout {
        /// The tab.
        tab: TabId,
        /// The layout; its slots name running instances.
        layout: Layout,
    },
}

impl Action {
    /// The action's stable name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::WorkspaceCreate { .. } => "workspace.create",
            Self::WorkspaceRename { .. } => "workspace.rename",
            Self::WorkspaceDelete { .. } => "workspace.delete",
            Self::SessionCreate { .. } => "session.create",
            Self::SessionRename { .. } => "session.rename",
            Self::SessionClose { .. } => "session.close",
            Self::SessionMove { .. } => "session.move",
            Self::TabCreate { .. } => "tab.create",
            Self::TabRename { .. } => "tab.rename",
            Self::TabClose { .. } => "tab.close",
            Self::TabMove { .. } => "tab.move",
            Self::TabSetLayout { .. } => "tab.set_layout",
        }
    }
}

/// What a create action made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Created {
    /// A new workspace.
    Workspace(WorkspaceId),
    /// A new session.
    Session(SessionId),
    /// A new tab.
    Tab(TabId),
}
