//! Device-local session selection and per-session active tabs
//! (07-projects.md PS-16..PS-18, PS-50..PS-58; 01-workspace.md WS-26,
//! WS-30).

use super::{DeckModel, WorkerModel};
use crate::error::DeckInputError;
use crate::extract::{SessionData, TabData};
use crate::surface::find_placement;
use crate::types::{FocusContext, WorkerId};

impl WorkerModel {
    /// Drops stale selection facts after a confirmed `/workspace` update and
    /// applies the R6 interim defaults (PS-53..PS-55).
    ///
    /// The remembered selected session survives when it still exists;
    /// otherwise the first confirmed session becomes selected, or `None`
    /// when the workspace is empty. Remembered active tabs survive only
    /// while their session and tab still exist.
    pub(super) fn normalize_selection(&mut self) {
        let selected_valid = self.selected_session.as_deref().is_some_and(|id| {
            self.workspace
                .sessions
                .iter()
                .any(|session| session.id == id)
        });
        if !selected_valid {
            self.selected_session = self
                .workspace
                .sessions
                .first()
                .map(|session| session.id.clone());
        }
        let workspace = &self.workspace;
        self.active_tabs.retain(|session_id, tab_id| {
            workspace
                .sessions
                .iter()
                .find(|session| &session.id == session_id)
                .is_some_and(|session| session.tabs.iter().any(|tab| &tab.id == tab_id))
        });
        if let Some(placement_id) = self.focus.placement() {
            match find_placement(&self.workspace, placement_id) {
                Some(instance) => {
                    self.focus = FocusContext::new(Some(placement_id.to_owned()), Some(instance));
                }
                None => {
                    self.focus = FocusContext::default();
                }
            }
        }
    }

    /// The currently selected confirmed session of this worker, if any.
    pub(super) fn selected(&self) -> Option<&SessionData> {
        let selected = self.selected_session.as_deref()?;
        self.workspace
            .sessions
            .iter()
            .find(|session| session.id == selected)
    }

    /// The active tab of `session`: its remembered tab when still present,
    /// otherwise its first tab (PS-52, PS-53).
    pub(super) fn active_tab<'a>(&self, session: &'a SessionData) -> Option<&'a TabData> {
        self.active_tabs
            .get(&session.id)
            .and_then(|tab_id| session.tabs.iter().find(|tab| &tab.id == tab_id))
            .or_else(|| session.tabs.first())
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
        model.selected_session = Some(session_id.to_owned());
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
        model.active_tabs.insert(session_id, tab_id.to_owned());
        Ok(())
    }
}
