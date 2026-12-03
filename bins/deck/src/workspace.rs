//! The PoC workspace as data: tabs, split trees, panes, focus (D40; specs/03-sessions.md,
//! Behavior 2, 7, 11–14). No NSH, no I/O: the root draws it and the link acts on what the
//! operations return.
//!
//! Rules:
//! - A pane holds nothing (the app picker), an instance being created, a live instance, an
//!   instance closing, or a failed create.
//! - `+` opens a tab whose one pane starts creating at once; a split opens a picker pane
//!   after the focused one and focuses it. Nothing is created until a pick.
//! - Closing a picker or a failed pane needs no confirmation; a live pane asks first, then
//!   shows `closing` until the worker drops the instance.
//! - A live pane goes away when its instance leaves `worker/apps` (shell exit, close done).
//!   Only an instance seen in the list once can leave it.
//! - A live pane whose instance is `failed` stays, marked failed, until the user closes it
//!   (specs/03-sessions.md, Behavior 16–18).
//! - A tab whose last pane goes away goes too.
//! - Reattach: each listed instance no pane shows opens a new tab, in `iid` order, as a live
//!   pane already seen; a `closing` one does not (specs/03-sessions.md, rules 20–26).
//! - Settings is a tab of one pane that never splits; a second open focuses it
//!   (specs/10-settings.md, rule 16; [`settings`]).
//!
//! TBD: move to `lattice-deck-core` with layouts as data (07-layouts.md).

use lattice_app::InstancePhase;
use lattice_builtin_apps::Builtin;
use lattice_deck_core::PaneId;
use lattice_deck_ui::workspace::{Axis, SplitNode};

/// An app the deck can open: id and display name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    pub(crate) id: String,
    pub(crate) name: String,
}

impl App {
    /// The built-in app `b`.
    pub(crate) fn of(b: &Builtin) -> Self {
        Self {
            id: b.id.to_owned(),
            name: b.name.to_owned(),
        }
    }
}

/// What a pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// The app picker.
    Picker,
    /// `create` sent; waiting for the instance id.
    Starting(App),
    /// A live instance. `seen`: it was in a `worker/apps` list. `failed`: its phase there
    /// is `failed`.
    Live {
        app: App,
        iid: u64,
        seen: bool,
        failed: bool,
    },
    /// `close` sent; waiting for the instance to leave `worker/apps`.
    Closing { app: App, iid: u64 },
    /// `create` failed with this code.
    Failed { app: App, code: String },
    /// The Settings tab's one pane (specs/10-settings.md, rule 16).
    Settings,
}

/// One pane.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pane {
    pub(crate) id: PaneId,
    pub(crate) content: Content,
    /// TTY (0) or Visual (1) for an agent in the pane. Kept here so it survives a re-render.
    pub(crate) mode: usize,
}

/// One tab: a split tree of panes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tab {
    pub(crate) name: String,
    pub(crate) root: SplitNode<Pane>,
    pub(crate) focused: PaneId,
    number: u16,
    next_pane: u16,
}

/// What a close request led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CloseAsk {
    /// The pane went away (picker or failed).
    Closed,
    /// The pane waits for confirmation ([`Workspace::confirming`]).
    Confirm,
    /// Nothing to close now (no pane, or a create in flight).
    Nothing,
}

/// Every tab, the active one, and the pane waiting for a close confirmation.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Workspace {
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    pub(crate) confirming: Option<PaneId>,
    next_tab: u16,
}

impl Workspace {
    /// The active tab.
    pub(crate) fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    /// The pane `id`.
    pub(crate) fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.tabs
            .iter()
            .flat_map(|t| t.root.leaves())
            .find(|p| p.id == id)
    }

    fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.tabs.iter_mut().find_map(|t| leaf_mut(&mut t.root, id))
    }

    /// A new tab whose one pane creates `app`, made active. Returns the pane.
    pub(crate) fn new_tab(&mut self, app: App) -> Option<PaneId> {
        let id = self.push_tab(app.name.clone(), Content::Starting(app))?;
        self.active = self.tabs.len().saturating_sub(1);
        Some(id)
    }

    /// A new last tab `name` with one pane showing `content`. The active tab stays.
    fn push_tab(&mut self, name: String, content: Content) -> Option<PaneId> {
        let number = self.next_tab.checked_add(1)?;
        self.next_tab = number;
        let id = PaneId::try_new(number, 1).ok()?;
        self.tabs.push(Tab {
            name,
            root: SplitNode::Leaf(Pane {
                id,
                content,
                mode: 0,
            }),
            focused: id,
            number,
            next_pane: 1,
        });
        Some(id)
    }

    /// Splits the focused pane of the active tab along `axis`: a picker pane after it, focused.
    /// The Settings tab never splits.
    pub(crate) fn split(&mut self, axis: Axis) -> Option<PaneId> {
        if self.settings_active() {
            return None;
        }
        let tab = self.tabs.get_mut(self.active)?;
        let n = tab.next_pane.checked_add(1)?;
        let id = PaneId::try_new(tab.number, n).ok()?;
        let at = tab.focused;
        let new = Pane {
            id,
            content: Content::Picker,
            mode: 0,
        };
        if !tab.root.split(&|p: &Pane| p.id == at, axis, new) {
            return None;
        }
        tab.next_pane = n;
        tab.focused = id;
        Some(id)
    }

    /// The picker pane `id` creates `app`. False when it is not a picker.
    pub(crate) fn pick(&mut self, id: PaneId, app: App) -> bool {
        match self.pane_mut(id) {
            Some(p) if p.content == Content::Picker => {
                p.content = Content::Starting(app);
                true
            }
            _ => false,
        }
    }

    /// The create of pane `id` gave `iid`. False when the pane is gone: close the instance.
    pub(crate) fn created(&mut self, id: PaneId, iid: u64) -> bool {
        let Some(p) = self.pane_mut(id) else {
            return false;
        };
        let Content::Starting(app) = &p.content else {
            return false;
        };
        let app = app.clone();
        p.content = Content::Live {
            app,
            iid,
            seen: false,
            failed: false,
        };
        true
    }

    /// The create of pane `id` failed with `code`.
    pub(crate) fn failed(&mut self, id: PaneId, code: String) {
        if let Some(p) = self.pane_mut(id)
            && let Content::Starting(app) = &p.content
        {
            let app = app.clone();
            p.content = Content::Failed { app, code };
        }
    }

    /// Focuses pane `id` (and its tab).
    /// Sets the TTY (0) or Visual (1) mode of pane `id`, wherever it is.
    pub(crate) fn set_mode(&mut self, id: PaneId, mode: usize) {
        if let Some(pane) = self.tabs.iter_mut().find_map(|t| leaf_mut(&mut t.root, id)) {
            pane.mode = mode;
        }
    }

    pub(crate) fn focus(&mut self, id: PaneId) {
        if let Some(i) = self.tabs.iter().position(|t| has(&t.root, id))
            && let Some(tab) = self.tabs.get_mut(i)
        {
            tab.focused = id;
            self.active = i;
        }
    }

    /// Shows tab `i`.
    pub(crate) fn select(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
        }
    }

    /// Focuses the pane after the focused one in the active tab, wrapping (mobile pager).
    pub(crate) fn next_pane(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let ids: Vec<PaneId> = tab.root.leaves().iter().map(|p| p.id).collect();
        let at = ids.iter().position(|id| *id == tab.focused).unwrap_or(0);
        if let Some(next) = ids.get(at.saturating_add(1)).or(ids.first()) {
            tab.focused = *next;
        }
    }

    /// `⌘W` on the focused pane of the active tab.
    pub(crate) fn ask_close(&mut self) -> CloseAsk {
        let Some(id) = self.tab().map(|t| t.focused) else {
            return CloseAsk::Nothing;
        };
        match self.pane(id).map(|p| &p.content) {
            Some(Content::Picker | Content::Failed { .. } | Content::Settings) => {
                self.remove(id);
                CloseAsk::Closed
            }
            Some(Content::Live { .. }) => {
                self.confirming = Some(id);
                CloseAsk::Confirm
            }
            _ => CloseAsk::Nothing,
        }
    }

    /// Confirms the pending close: the pane shows `closing`. Returns the instance to close.
    pub(crate) fn confirm_close(&mut self) -> Option<u64> {
        let id = self.confirming.take()?;
        let p = self.pane_mut(id)?;
        let Content::Live { app, iid, .. } = &p.content else {
            return None;
        };
        let (app, iid) = (app.clone(), *iid);
        p.content = Content::Closing { app, iid };
        Some(iid)
    }

    /// Drops the pending close.
    pub(crate) fn cancel_close(&mut self) {
        self.confirming = None;
    }

    /// The instances now in `worker/apps`, with their phase: live panes see theirs and its
    /// phase; a pane whose instance was seen (or is closing) and left the list goes away.
    /// A `failed` instance stays listed, so its pane stays (Behavior 16).
    pub(crate) fn instances(&mut self, listed: &[(u64, InstancePhase)]) {
        let phase_of = |iid: u64| listed.iter().find(|(i, _)| *i == iid).map(|(_, p)| *p);
        let mut gone = Vec::new();
        for tab in &mut self.tabs {
            for_each_leaf(&mut tab.root, &mut |p| match &mut p.content {
                Content::Live {
                    iid, seen, failed, ..
                } if phase_of(*iid).is_some() => {
                    *seen = true;
                    *failed = phase_of(*iid) == Some(InstancePhase::Failed);
                }
                Content::Live { seen: true, .. } => gone.push(p.id),
                Content::Closing { iid, .. } if phase_of(*iid).is_none() => gone.push(p.id),
                _ => {}
            });
        }
        for id in gone {
            self.remove(id);
        }
    }

    /// Reattach (specs/03-sessions.md, rules 20–26): a new tab for each `listed` instance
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
    /// first): pane `id` goes and the other pane takes focus (specs/03-sessions.md, rule 22).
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

    /// Removes pane `id`; its tab goes with its last pane.
    pub(crate) fn remove(&mut self, id: PaneId) {
        if self.confirming == Some(id) {
            self.confirming = None;
        }
        let Some(i) = self.tabs.iter().position(|t| has(&t.root, id)) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(i) else {
            return;
        };
        if tab.root.remove(&|p: &Pane| p.id == id).is_some() {
            if tab.focused == id
                && let Some(first) = tab.root.leaves().first()
            {
                tab.focused = first.id;
            }
            return;
        }
        // The only pane: the tab goes.
        self.tabs.remove(i);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
    }
}

/// Whether pane `p` shows instance `iid` (live or closing).
fn shows(p: &Pane, iid: u64) -> bool {
    matches!(&p.content,
        Content::Live { iid: i, .. } | Content::Closing { iid: i, .. } if *i == iid)
}

fn has(node: &SplitNode<Pane>, id: PaneId) -> bool {
    node.leaves().iter().any(|p| p.id == id)
}

fn leaf_mut(node: &mut SplitNode<Pane>, id: PaneId) -> Option<&mut Pane> {
    match node {
        SplitNode::Leaf(p) => (p.id == id).then_some(p),
        SplitNode::Split { children, .. } => children.iter_mut().find_map(|(_, c)| leaf_mut(c, id)),
    }
}

fn for_each_leaf(node: &mut SplitNode<Pane>, f: &mut dyn FnMut(&mut Pane)) {
    match node {
        SplitNode::Leaf(p) => f(p),
        SplitNode::Split { children, .. } => {
            for (_, c) in children {
                for_each_leaf(c, f);
            }
        }
    }
}

mod settings;

#[cfg(test)]
mod tests;
