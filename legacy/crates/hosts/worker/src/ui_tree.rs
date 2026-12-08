//! The worker's shared UI tree: worker → workspace → session → tab → slot
//! (02-sync.md › Shared UI state, rules 6, 7, 11 and 12; specs/features/workspaces-sessions.md › Remote view).
//! Sans-IO: one owner applies [`Action`]s through `&mut self`; [`UiStore`] persists it.

mod action;
mod disk;
mod error;
mod file;
mod layout;
mod nodes;

use std::collections::BTreeSet;

pub use action::{Action, Created};
pub use disk::UiFileError;
pub use error::UiError;
pub use file::{StoreError, UI_TREE_FILE, UiStore};
use lattice_app::InstanceId;
pub use layout::{Layout, MAX_LAYOUT_DEPTH, Node, SplitDir};
pub use nodes::{Session, SessionId, Tab, TabId, Workspace, WorkspaceId};

/// One worker's tree. Starts empty at version 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiTree {
    version: u64,
    next_id: u64,
    workspaces: Vec<Workspace>,
}

impl Default for UiTree {
    fn default() -> Self {
        Self {
            version: 0,
            next_id: 1,
            workspaces: Vec::new(),
        }
    }
}

impl UiTree {
    /// Raised by 1 on each applied action.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// The workspaces, in order.
    pub fn workspaces(&self) -> &[Workspace] {
        &self.workspaces
    }

    /// Applies `action`; `instances` are the instances this worker runs now. Raises the
    /// version by 1 and returns what a create made.
    ///
    /// # Errors
    ///
    /// The [`UiError`] that refused it. A refused action changes nothing.
    pub fn apply(
        &mut self,
        action: Action,
        instances: &BTreeSet<InstanceId>,
    ) -> Result<Option<Created>, UiError> {
        use Action as A;
        let created = match action {
            A::WorkspaceCreate { name, folder } => Some(self.workspace_create(name, folder)?),
            A::WorkspaceRename { workspace, name } => none(self.ws_rename(workspace, name))?,
            A::WorkspaceDelete { workspace } => none(self.ws_delete(workspace))?,
            A::SessionCreate { workspace, name } => Some(self.session_create(workspace, name)?),
            A::SessionRename { session, name } => none(self.session_rename(session, name))?,
            A::SessionClose { session } => none(self.session_close(session))?,
            A::SessionMove {
                session,
                workspace,
                index,
            } => none(self.session_move(session, workspace, index))?,
            A::TabCreate {
                session,
                name,
                layout,
            } => Some(self.tab_create(session, name, layout, instances)?),
            A::TabRename { tab, name } => none(self.tab_rename(tab, name))?,
            A::TabClose { tab } => none(self.tab_close(tab))?,
            A::TabMove {
                tab,
                session,
                index,
            } => none(self.tab_move(tab, session, index))?,
            A::TabSetLayout { tab, layout } => none(self.tab_set_layout(tab, layout, instances))?,
        };
        self.version = self.version.saturating_add(1);
        Ok(created)
    }

    fn workspace_create(&mut self, name: String, folder: String) -> Result<Created, UiError> {
        let name = checked_name(name)?;
        if folder.trim().is_empty() {
            return Err(UiError::InvalidFolder);
        }
        let id = WorkspaceId(self.alloc());
        let sessions = Vec::new();
        self.workspaces.push(Workspace {
            id,
            name,
            folder,
            sessions,
        });
        Ok(Created::Workspace(id))
    }

    fn session_create(&mut self, ws: WorkspaceId, name: String) -> Result<Created, UiError> {
        let w = self.ws_at(ws)?;
        let name = checked_name(name)?;
        let id = SessionId(self.alloc());
        let tabs = Vec::new();
        self.workspaces[w].sessions.push(Session { id, name, tabs });
        Ok(Created::Session(id))
    }

    fn session_move(
        &mut self,
        id: SessionId,
        to: WorkspaceId,
        index: usize,
    ) -> Result<(), UiError> {
        let (w, s) = self.session_at(id)?;
        let t = self.ws_at(to)?;
        let len = self.workspaces[t].sessions.len();
        if index > len.saturating_sub(usize::from(w == t)) {
            return Err(UiError::BadIndex);
        }
        let session = self.workspaces[w].sessions.remove(s);
        self.workspaces[t].sessions.insert(index, session);
        Ok(())
    }

    fn tab_create(
        &mut self,
        session: SessionId,
        name: String,
        layout: Layout,
        instances: &BTreeSet<InstanceId>,
    ) -> Result<Created, UiError> {
        let (w, s) = self.session_at(session)?;
        let name = checked_name(name)?;
        layout.check_instances(instances)?;
        let id = TabId(self.alloc());
        let tab = Tab { id, name, layout };
        self.workspaces[w].sessions[s].tabs.push(tab);
        Ok(Created::Tab(id))
    }

    fn tab_move(&mut self, id: TabId, to: SessionId, index: usize) -> Result<(), UiError> {
        let (w, s, t) = self.tab_at(id)?;
        let (tw, ts) = self.session_at(to)?;
        let len = self.workspaces[tw].sessions[ts].tabs.len();
        if index > len.saturating_sub(usize::from((w, s) == (tw, ts))) {
            return Err(UiError::BadIndex);
        }
        let tab = self.workspaces[w].sessions[s].tabs.remove(t);
        self.workspaces[tw].sessions[ts].tabs.insert(index, tab);
        Ok(())
    }

    fn ws_rename(&mut self, id: WorkspaceId, name: String) -> Result<(), UiError> {
        let w = self.ws_at(id)?;
        self.workspaces[w].name = checked_name(name)?;
        Ok(())
    }

    fn ws_delete(&mut self, id: WorkspaceId) -> Result<(), UiError> {
        let w = self.ws_at(id)?;
        if !self.workspaces[w].sessions.is_empty() {
            return Err(UiError::NotEmpty);
        }
        self.workspaces.remove(w);
        Ok(())
    }

    fn session_rename(&mut self, id: SessionId, name: String) -> Result<(), UiError> {
        let (w, s) = self.session_at(id)?;
        self.workspaces[w].sessions[s].name = checked_name(name)?;
        Ok(())
    }

    fn session_close(&mut self, id: SessionId) -> Result<(), UiError> {
        let (w, s) = self.session_at(id)?;
        if !self.workspaces[w].sessions[s].tabs.is_empty() {
            return Err(UiError::NotEmpty);
        }
        self.workspaces[w].sessions.remove(s);
        Ok(())
    }

    fn tab_rename(&mut self, id: TabId, name: String) -> Result<(), UiError> {
        let (w, s, t) = self.tab_at(id)?;
        self.workspaces[w].sessions[s].tabs[t].name = checked_name(name)?;
        Ok(())
    }

    fn tab_close(&mut self, id: TabId) -> Result<(), UiError> {
        let (w, s, t) = self.tab_at(id)?;
        self.workspaces[w].sessions[s].tabs.remove(t);
        Ok(())
    }

    fn tab_set_layout(
        &mut self,
        id: TabId,
        layout: Layout,
        instances: &BTreeSet<InstanceId>,
    ) -> Result<(), UiError> {
        let (w, s, t) = self.tab_at(id)?;
        layout.check_instances(instances)?;
        self.workspaces[w].sessions[s].tabs[t].layout = layout;
        Ok(())
    }

    /// A fresh id. Call it only once the action can no longer be refused.
    fn alloc(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    fn ws_at(&self, id: WorkspaceId) -> Result<usize, UiError> {
        let found = self.workspaces.iter().position(|w| w.id == id);
        found.ok_or(UiError::WorkspaceNotFound)
    }

    fn session_at(&self, id: SessionId) -> Result<(usize, usize), UiError> {
        let mut at = self.workspaces.iter().enumerate().flat_map(|(w, ws)| {
            let s = ws.sessions.iter().position(|s| s.id == id);
            s.map(|s| (w, s))
        });
        at.next().ok_or(UiError::SessionNotFound)
    }

    fn tab_at(&self, id: TabId) -> Result<(usize, usize, usize), UiError> {
        let sessions = self.workspaces.iter().enumerate().flat_map(|(w, ws)| {
            ws.sessions
                .iter()
                .enumerate()
                .map(move |(s, se)| (w, s, se))
        });
        let mut at = sessions.flat_map(|(w, s, se)| {
            let t = se.tabs.iter().position(|t| t.id == id);
            t.map(|t| (w, s, t))
        });
        at.next().ok_or(UiError::TabNotFound)
    }
}

/// No created item: `Ok(None)` for `Ok(())`.
fn none(res: Result<(), UiError>) -> Result<Option<Created>, UiError> {
    res.map(|()| None)
}

/// `name` when it is not blank.
fn checked_name(name: String) -> Result<String, UiError> {
    if name.trim().is_empty() {
        return Err(UiError::InvalidName);
    }
    Ok(name)
}

#[cfg(test)]
mod tests;
