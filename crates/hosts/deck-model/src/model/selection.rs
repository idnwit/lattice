//! Device-local session selection and per-session active tabs
//! (07-projects.md PS-16..PS-18, PS-50..PS-58; 01-workspace.md WS-26,
//! WS-30).

use std::collections::BTreeMap;

use super::{DeckModel, WorkerModel};
use crate::error::DeckInputError;
use crate::extract::{SessionData, TabData, WorkspaceData};
use crate::surface::find_placement;
use crate::types::{FocusContext, WorkerId};

/// What one window selected on one worker, all device-local.
#[derive(Clone, Debug, Default)]
pub(super) struct Selection {
    /// Selected session id (PS-16, PS-50).
    pub(super) session: Option<String>,
    /// Active tab id per session id (PS-50, PS-52).
    pub(super) tabs: BTreeMap<String, String>,
    /// Pane focus (WS-27).
    pub(super) focus: FocusContext,
}

impl Selection {
    /// Drops tabs and pane focus that confirmed state no longer has.
    pub(super) fn keep_existing(&mut self, workspace: &WorkspaceData) {
        self.tabs.retain(|session_id, tab_id| {
            workspace
                .sessions
                .iter()
                .find(|session| &session.id == session_id)
                .is_some_and(|session| session.tabs.iter().any(|tab| &tab.id == tab_id))
        });
        if let Some(placement_id) = self.focus.placement() {
            match find_placement(workspace, placement_id) {
                Some(instance) => {
                    self.focus = FocusContext::new(Some(placement_id.to_owned()), Some(instance));
                }
                None => {
                    self.focus = FocusContext::default();
                }
            }
        }
    }

    /// The selected session, while confirmed state has it.
    pub(super) fn session_in<'a>(&self, workspace: &'a WorkspaceData) -> Option<&'a SessionData> {
        let selected = self.session.as_deref()?;
        workspace
            .sessions
            .iter()
            .find(|session| session.id == selected)
    }

    /// The active tab of `session`: its remembered tab when still present,
    /// otherwise its first tab (PS-52, PS-53).
    pub(super) fn active_tab<'a>(&self, session: &'a SessionData) -> Option<&'a TabData> {
        self.tabs
            .get(&session.id)
            .and_then(|tab_id| session.tabs.iter().find(|tab| &tab.id == tab_id))
            .or_else(|| session.tabs.first())
    }
}

impl WorkerModel {
    /// Aligns instance focus with the visible tab (FU-21): focus stays while
    /// it names a placement of the active tab, otherwise the tab's first
    /// placement takes it, or none when the tab or session has none.
    pub(super) fn realign_focus(&mut self) {
        let target = {
            let session = self.selection.session_in(&self.workspace);
            session.and_then(|session| {
                let placements = self
                    .selection
                    .active_tab(session)
                    .map_or(&[][..], |tab| tab.placements.as_slice());
                let kept = self
                    .selection
                    .focus
                    .placement()
                    .and_then(|id| placements.iter().find(|placement| placement.id == id));
                kept.or_else(|| placements.first())
                    .map(|placement| (placement.id.clone(), placement.instance.clone()))
            })
        };
        self.selection.focus = target.map_or_else(FocusContext::default, |(id, instance)| {
            FocusContext::new(Some(id), Some(instance))
        });
    }

    /// Drops stale selection facts after a confirmed `/workspace` update and
    /// applies the R6 interim defaults (PS-53..PS-55).
    ///
    /// The remembered selected session survives when it still exists;
    /// otherwise the first confirmed session becomes selected, or `None`
    /// when the workspace is empty. Remembered active tabs survive only
    /// while their session and tab still exist.
    pub(super) fn normalize_selection(&mut self) {
        if self.selected().is_none() {
            self.selection.session = self
                .workspace
                .sessions
                .first()
                .map(|session| session.id.clone());
        }
        self.selection.keep_existing(&self.workspace);
        self.realign_focus();
    }

    /// The currently selected confirmed session of this worker, if any.
    pub(super) fn selected(&self) -> Option<&SessionData> {
        self.selection.session_in(&self.workspace)
    }
}

impl DeckModel {
    /// Selects one confirmed session of `worker` as device-local chrome
    /// (PS-16, PS-18, PS-56).
    pub(super) fn select_session(
        &mut self,
        worker: &WorkerId,
        session_id: &str,
    ) -> Result<(), DeckInputError> {
        let model = self
            .workers
            .get_mut(worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        if !model
            .workspace
            .sessions
            .iter()
            .any(|session| session.id == session_id)
        {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        model.selection.session = Some(session_id.to_owned());
        model.realign_focus();
        Ok(())
    }

    /// Selects a tab of `worker`'s selected session as device-local chrome
    /// (PS-52, PS-56).
    pub(super) fn select_tab(
        &mut self,
        worker: &WorkerId,
        tab_id: &str,
    ) -> Result<(), DeckInputError> {
        let model = self
            .workers
            .get_mut(worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let session = model
            .selected()
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        if !session.tabs.iter().any(|tab| tab.id == tab_id) {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        let session_id = session.id.clone();
        model.selection.tabs.insert(session_id, tab_id.to_owned());
        model.realign_focus();
        Ok(())
    }
}
