//! Reattach on the workspace (specs/features/workspaces-sessions.md, rules 20–26): a tab for each listed
//! instance no pane shows, and a create that names an instance already shown.

use lattice_app::InstancePhase;
use lattice_deck_core::PaneId;

use super::{App, Content, Pane, Workspace};

impl Workspace {
    /// Reattach (specs/features/workspaces-sessions.md, rules 20–26): a new tab for each `listed` instance
    /// that no pane shows, in `iid` order, except a `closing` one. The active tab stays.
    /// Returns the new panes and their instances.
    pub(crate) fn reattach(&mut self, listed: &[(u64, InstancePhase, App)]) -> Vec<(PaneId, u64)> {
        let mut new: Vec<&(u64, InstancePhase, App)> = listed
            .iter()
            .filter(|(iid, phase, _)| *phase != InstancePhase::Closing && !self.is_shown(*iid))
            .collect();
        new.sort_by_key(|(iid, _, _)| *iid);
        new.dedup_by_key(|(iid, _, _)| *iid);
        let mut opened = Vec::new();
        for (iid, phase, app) in new {
            let content = Content::Live {
                app: app.clone(),
                iid: *iid,
                seen: true,
                failed: *phase == InstancePhase::Failed,
            };
            if let Some(id) = self.push_tab(app.name.clone(), content) {
                opened.push((id, *iid));
            }
        }
        opened
    }

    /// The create of pane `id` gave `iid`, which another pane already shows (reattached
    /// first): pane `id` goes and the other pane takes focus (specs/features/workspaces-sessions.md, rule 22).
    /// False when no other pane shows `iid`.
    pub(crate) fn shown_elsewhere(&mut self, id: PaneId, iid: u64) -> bool {
        let other = self
            .tabs
            .iter()
            .flat_map(|t| t.root.leaves())
            .find(|p| p.id != id && shows(p, iid))
            .map(|p| p.id);
        let Some(other) = other else {
            return false;
        };
        self.remove(id);
        self.focus(other);
        true
    }

    /// Whether a pane shows instance `iid` (live or closing).
    fn is_shown(&self, iid: u64) -> bool {
        self.tabs
            .iter()
            .flat_map(|t| t.root.leaves())
            .any(|p| shows(p, iid))
    }
}

/// Whether pane `p` shows instance `iid` (live or closing).
fn shows(p: &Pane, iid: u64) -> bool {
    matches!(&p.content,
        Content::Live { iid: i, .. } | Content::Closing { iid: i, .. } if *i == iid)
}
