//! Detached windows: which content is shown where, and the selection each
//! window keeps (`docs/specs/ui/14-windows.md`).

use std::mem;

use lattice_input_events::InputEvent;
use lattice_workspace::InstanceId;

use super::selection::Selection;
use super::{DeckModel, WorkerModel};
use crate::app_picker::AppPickerState;
use crate::context_actions::{DestructiveConfirmState, RenameState};
use crate::error::DeckInputError;
use crate::extract::{SessionData, TabData};
use crate::input::{ChromeInput, ViewerInput};
use crate::shell_frame::ShellFrame;
use crate::types::{FocusContext, WorkerId};
use crate::window::{WindowKey, answers_dialog};

impl WorkerModel {
    /// The session and tab `window` was opened for, while both still exist.
    fn window_content(&self, window: &WindowKey) -> Option<(&SessionData, Option<&TabData>)> {
        let mut sessions = self.workspace.sessions.iter();
        match window {
            WindowKey::Main => None,
            WindowKey::Session { id, .. } => sessions
                .find(|session| &session.id == id)
                .map(|session| (session, None)),
            WindowKey::Tab { id, .. } => sessions.find_map(|session| {
                let tab = session.tabs.iter().find(|tab| &tab.id == id)?;
                Some((session, Some(tab)))
            }),
        }
    }

    /// What `window` shows first: the tab and pane focused in the old place,
    /// or the first pane of its tab (WN-21).
    fn first_selection(&self, window: &WindowKey) -> Option<Selection> {
        let (session, tab) = self.window_content(window)?;
        let mut selection = self.selection.clone();
        selection.session = Some(session.id.clone());
        if let Some(tab) = tab {
            selection.tabs.insert(session.id.clone(), tab.id.clone());
        }
        let shown = selection.active_tab(session);
        let placements = shown.map_or(&[][..], |tab| &tab.placements);
        let focused = placements
            .iter()
            .find(|placement| Some(placement.id.as_str()) == selection.focus.placement())
            .or_else(|| placements.first());
        selection.focus = focused.map_or_else(FocusContext::default, |placement| {
            FocusContext::new(Some(placement.id.clone()), Some(placement.instance.clone()))
        });
        Some(selection)
    }
}

impl DeckModel {
    /// The detached windows; every one shows content that exists.
    pub fn detached_windows(&self) -> impl Iterator<Item = &WindowKey> {
        self.windows.keys()
    }

    /// Runs `f` with the selection of `window` in place of the main one, and
    /// always puts the main one back. `None` when the window is not open.
    ///
    /// Everything outside this function sees the main selection, so confirmed
    /// state is ingested with it in place.
    pub(super) fn in_window<R>(
        &mut self,
        window: &WindowKey,
        f: impl FnOnce(&mut Self) -> R,
    ) -> Option<R> {
        let Some(worker) = window.worker() else {
            return Some(f(self));
        };
        let own = self.windows.get(window)?.clone();
        let model = self.workers.get_mut(worker)?;
        let main = mem::replace(&mut model.selection, own);
        let active = self.active_worker.replace(worker.clone());
        let outer = mem::replace(&mut self.current_window, window.clone());
        let result = f(self);
        self.current_window = outer;
        self.active_worker = active;
        if let Some(model) = self.workers.get_mut(worker) {
            let own = mem::replace(&mut model.selection, main);
            // Absent when `f` brought this very window back.
            if let Some(slot) = self.windows.get_mut(window) {
                *slot = own;
            }
        }
        Some(result)
    }

    /// Routes one chrome input made in `window`.
    ///
    /// # Errors
    ///
    /// The window is not open or does not offer the input, or
    /// [`Self::route_input`] refuses it.
    pub fn route_chrome_in(
        &mut self,
        window: &WindowKey,
        chrome: ChromeInput,
    ) -> Result<ChromeInput, DeckInputError> {
        let owns_dialogs = self.dialog_window == *window;
        if !window.offers(&chrome) || (!owns_dialogs && answers_dialog(&chrome)) {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        let opens_dialog = matches!(
            chrome,
            ChromeInput::OpenAppPicker(_)
                | ChromeInput::OpenRename(_)
                | ChromeInput::OpenDestructiveConfirm(_)
        );
        let others = (opens_dialog && !owns_dialogs).then(|| self.take_dialogs());
        let routed = self
            .in_window(window, |model| model.route_chrome(chrome))
            .unwrap_or(Err(DeckInputError::UnknownChromeTarget));
        // The dialog of another window gives way only to one that opened
        // (WN-25).
        if let Some(others) = others {
            if routed.is_ok() {
                self.dialog_window = window.clone();
            } else {
                (self.app_picker, self.rename, self.destructive_confirm) = others;
            }
        }
        routed
    }

    /// The frame of one window; `None` when it is not open. A dialog is only
    /// on the frame of the window that opened it (WN-24).
    pub fn window_frame(&mut self, window: &WindowKey) -> Option<ShellFrame> {
        let owns_dialogs = self.dialog_window == *window;
        let mut frame = self.in_window(window, |model| model.shell_frame())?;
        frame.hide_dialogs(owns_dialogs);
        Some(frame)
    }

    /// The placement of `instance` that `window` shows as its focused pane.
    pub fn focused_placement(
        &self,
        window: &WindowKey,
        worker: &WorkerId,
        instance: &InstanceId,
    ) -> Option<&str> {
        let of = window.worker().or(self.active_worker.as_ref())?;
        if of != worker {
            return None;
        }
        let model = self.workers.get(worker)?;
        let selection = match window {
            WindowKey::Main => &model.selection,
            _ => self.windows.get(window)?,
        };
        let session = selection.session_in(&model.workspace)?;
        let tab = selection.active_tab(session)?;
        let focused = selection.focus.placement()?;
        let mut placements = tab.placements.iter();
        let pane = placements.find(|placement| placement.id == focused)?;
        let shown = self.shown_in(worker, session, Some(tab)) == *window;
        (shown && pane.instance == *instance).then_some(pane.id.as_str())
    }

    /// Notes that `window` became the active OS window.
    pub fn activate_window(&mut self, window: &WindowKey) {
        self.recent_windows.retain(|recent| recent != window);
        self.recent_windows.push(window.clone());
    }

    /// Whether `window` must keep this resize to itself: another window has
    /// the same instance focused and was active later (WN-28).
    pub fn withholds_resize(
        &self,
        window: &WindowKey,
        worker: &WorkerId,
        input: &ViewerInput,
    ) -> bool {
        if !matches!(input.event(), InputEvent::Resize { .. }) {
            return false;
        }
        let mut latest_first = self.recent_windows.iter().rev();
        latest_first
            .find(|recent| {
                self.focused_placement(recent, worker, input.instance())
                    .is_some()
            })
            .is_some_and(|sender| sender != window)
    }

    /// Titles of the tabs in `session` of `worker`.
    pub fn tab_titles(&self, worker: &WorkerId, session: &str) -> Vec<&str> {
        let model = self.workers.get(worker).into_iter();
        model
            .flat_map(|model| &model.workspace.sessions)
            .filter(|entry| entry.id == session)
            .flat_map(|entry| &entry.tabs)
            .map(|tab| tab.title.as_str())
            .collect()
    }

    /// The window that shows `tab`, or `session` as a whole (WN-8).
    pub(super) fn shown_in(
        &self,
        worker: &WorkerId,
        session: &SessionData,
        tab: Option<&TabData>,
    ) -> WindowKey {
        let of_tab = tab.map(|tab| WindowKey::Tab {
            worker: worker.clone(),
            id: tab.id.clone(),
        });
        let of_session = WindowKey::Session {
            worker: worker.clone(),
            id: session.id.clone(),
        };
        of_tab
            .into_iter()
            .chain([of_session])
            .find(|window| self.windows.contains_key(window))
            .unwrap_or_default()
    }

    /// Moves content into its own window (WN-1); a second request changes
    /// nothing.
    pub(super) fn detach(&mut self, window: &WindowKey) -> Result<(), DeckInputError> {
        if self.windows.contains_key(window) {
            return Ok(());
        }
        let selection = window
            .worker()
            .and_then(|worker| self.workers.get(worker))
            .and_then(|model| model.first_selection(window))
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        self.windows.insert(window.clone(), selection);
        Ok(())
    }

    /// Brings the content of `window` back and closes the dialog it has open
    /// (WN-26). A window that is not open changes nothing.
    pub fn bring_back(&mut self, window: &WindowKey) {
        if self.windows.remove(window).is_none() {
            return;
        }
        self.recent_windows.retain(|recent| recent != window);
        if self.dialog_window == *window {
            drop(self.take_dialogs());
            self.dialog_window = WindowKey::Main;
        }
    }

    /// Follows confirmed `/workspace` state of `worker`: a window whose
    /// content is gone closes, every other keeps only what still exists.
    pub(super) fn reconcile_windows(&mut self, worker: &WorkerId) {
        let Some(model) = self.workers.get(worker) else {
            return;
        };
        let mut gone = Vec::new();
        for (window, selection) in &mut self.windows {
            if window.worker() != Some(worker) {
                continue;
            }
            match model.window_content(window) {
                Some((session, tab)) => {
                    selection.session = Some(session.id.clone());
                    if let Some(tab) = tab {
                        selection.tabs.insert(session.id.clone(), tab.id.clone());
                    }
                    selection.keep_existing(&model.workspace);
                }
                None => gone.push(window.clone()),
            }
        }
        for window in gone {
            self.bring_back(&window);
        }
    }

    /// Closes the dialogs the deck has once (WN-25) and returns them.
    fn take_dialogs(&mut self) -> (AppPickerState, RenameState, DestructiveConfirmState) {
        (
            mem::take(&mut self.app_picker),
            mem::take(&mut self.rename),
            mem::take(&mut self.destructive_confirm),
        )
    }
}
