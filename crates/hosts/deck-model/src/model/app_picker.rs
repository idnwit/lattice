//! App-picker routing, target validation, and host outcome reports
//! (`docs/specs/ui/08-app-picker.md`, AP-1..AP-33).

use super::{DeckModel, WorkerModel};
use crate::app_picker::{APP_OFFLINE_CODE, AppPickerEntry, AppPickerState, AppPickerTarget};
use crate::error::DeckInputError;
use crate::extract::WorkspaceData;
use crate::types::WorkerId;

/// Resolves the project id of a picker target in confirmed `/workspace`.
fn target_project<'a>(workspace: &'a WorkspaceData, target: &AppPickerTarget) -> Option<&'a str> {
    if let Some(session) = target.session() {
        return workspace
            .sessions
            .iter()
            .find(|entry| entry.id == session)
            .map(|entry| entry.project.as_str());
    }
    let tab = target.tab()?;
    workspace
        .sessions
        .iter()
        .find(|session| session.tabs.iter().any(|entry| entry.id == tab))
        .map(|session| session.project.as_str())
}

impl WorkerModel {
    fn target_project(&self, target: &AppPickerTarget) -> Option<&str> {
        target_project(&self.workspace, target)
    }
}

impl DeckModel {
    /// Installs the host-supplied picker entries (AP-1..AP-3).
    ///
    /// The default model supplies none; the shipping deck supplies the
    /// built-in terminal entry and the local Docker test setup build also
    /// supplies the test-only sample entry.
    pub fn set_picker_entries(&mut self, entries: Vec<AppPickerEntry>) {
        self.picker_entries = entries;
    }

    /// Host-supplied picker entries currently configured.
    pub fn picker_entries(&self) -> &[AppPickerEntry] {
        &self.picker_entries
    }

    /// Whether `worker` has an in-flight picker creation (AP-25).
    pub fn app_picker_pending(&self, worker: &WorkerId) -> bool {
        self.app_picker_pending.contains_key(worker)
    }

    /// Project id of `target` resolved from `worker`'s confirmed `/workspace`.
    ///
    /// `None` for an unknown worker or a target absent from confirmed state.
    pub fn target_project(&self, worker: &WorkerId, target: &AppPickerTarget) -> Option<&str> {
        self.workers.get(worker)?.target_project(target)
    }

    /// Opens the app picker for `target` against the active worker (AP-14,
    /// AP-15, AP-18, AP-32).
    ///
    /// An already open picker keeps its worker binding, target, and state.
    /// Without an active worker, or with a target absent from confirmed
    /// `/workspace`, opening is refused and nothing opens.
    pub(super) fn open_app_picker(
        &mut self,
        target: AppPickerTarget,
    ) -> Result<(), DeckInputError> {
        if matches!(self.app_picker, AppPickerState::Open { .. }) {
            return Ok(());
        }
        let worker = self
            .active_worker
            .clone()
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let model = self
            .workers
            .get(&worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        if model.target_project(&target).is_none() {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        self.app_picker = AppPickerState::Open {
            worker,
            target,
            error: None,
        };
        Ok(())
    }

    /// Closes the picker without cancelling any in-flight creation (AP-21).
    pub(super) fn close_app_picker(&mut self) {
        self.app_picker = AppPickerState::Closed;
    }

    /// Gates one entry choice while the picker is open (AP-24..AP-26).
    ///
    /// The entry must be host-supplied; a duplicate while pending is `Busy`;
    /// an absent target records its stable code without starting; an unusable
    /// link records `app.offline` without starting (AP-26).
    pub(super) fn gate_app_picker_submit(&mut self, app: &str) -> Result<(), DeckInputError> {
        let (worker, target) = match &self.app_picker {
            AppPickerState::Open { worker, target, .. } => (worker.clone(), target.clone()),
            AppPickerState::Closed => return Err(DeckInputError::UnknownChromeTarget),
        };
        let Some(model) = self.workers.get(&worker) else {
            return Err(DeckInputError::UnknownChromeTarget);
        };
        if !self.picker_entries.iter().any(|entry| entry.app() == app) {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        if self.app_picker_pending.contains_key(&worker) {
            return Err(DeckInputError::Busy);
        }
        if model.target_project(&target).is_none() {
            let code = target.missing_code();
            self.set_app_picker_error(&worker, Some(code));
            return Err(DeckInputError::UnknownChromeTarget);
        }
        if !model.config.link().usable() {
            self.set_app_picker_error(&worker, Some(APP_OFFLINE_CODE));
            return Err(DeckInputError::LinkUnusable);
        }
        self.set_app_picker_error(&worker, None);
        self.app_picker_pending
            .insert(worker, self.current_window.clone());
        Ok(())
    }

    fn set_app_picker_error(&mut self, worker: &WorkerId, code: Option<&'static str>) {
        if let AppPickerState::Open {
            worker: open_worker,
            error,
            ..
        } = &mut self.app_picker
            && open_worker == worker
        {
            *error = code;
        }
    }

    /// Reports that `worker`'s picker submission was accepted and remains
    /// pending (AP-25).
    pub fn report_app_picker_succeeded(&mut self, worker: &WorkerId) {
        if !self.app_picker_pending.contains_key(worker) {
            return;
        }
        self.set_app_picker_error(worker, None);
    }

    /// Reports a stable failure code of `worker`'s in-flight picker creation
    /// (AP-9, AP-27).
    ///
    /// Only an in-flight picker creation settles; a late code is dropped. A
    /// visible picker bound to `worker` stays open and carries the code.
    pub fn report_app_picker_error(&mut self, worker: &WorkerId, code: &'static str) {
        if self.app_picker_pending.remove(worker).is_none() {
            return;
        }
        self.set_app_picker_error(worker, Some(code));
    }

    /// Reports a confirmed `Created` outcome of `worker`'s picker creation
    /// (AP-8, AP-20, AP-28, AP-33): pending clears, that worker's visible picker
    /// closes, and `tab` becomes the active tab of its session when confirmed
    /// `/workspace` contains it, in the window that started the creation
    /// (WN-27). No placement is added; shared rows come only from the
    /// confirmed replica.
    pub fn report_app_picker_created(&mut self, worker: &WorkerId, tab: Option<&str>) {
        let Some(window) = self.app_picker_pending.remove(worker) else {
            return;
        };
        if let AppPickerState::Open {
            worker: open_worker,
            ..
        } = &self.app_picker
            && open_worker == worker
        {
            self.app_picker = AppPickerState::Closed;
        }
        let Some(tab) = tab else {
            return;
        };
        // `None`: that window closed, so no window selects the tab (WN-27).
        let _selected = self.in_window(&window, |model| model.activate_tab(worker, tab));
    }

    fn activate_tab(&mut self, worker: &WorkerId, tab: &str) {
        let Some(model) = self.workers.get_mut(worker) else {
            return;
        };
        let session = model
            .workspace
            .sessions
            .iter()
            .find(|session| session.tabs.iter().any(|entry| entry.id == tab))
            .map(|session| session.id.clone());
        if let Some(session_id) = session {
            model.selection.session = Some(session_id.clone());
            model.selection.tabs.insert(session_id, tab.to_owned());
        }
    }
}
