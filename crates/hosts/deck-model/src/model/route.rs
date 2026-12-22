//! Input routing: chrome commands, viewer events, and refusal notices.

use lattice_input_events::{InputEventRecord, encode_event, validate_event};

use super::DeckModel;
use crate::add_worker::AddWorkerState;
use crate::error::DeckInputError;
use crate::input::{ChromeInput, InputRoute, ShellInput, ViewerInput};
use crate::notice::{input_label, notice_kind};
use crate::surface::{
    declares, find_placement, project_surface, valid_fragment, validate_widget_event,
};
use crate::types::{FocusContext, ShellSurface, WorkerId};

impl DeckModel {
    /// Routes input either to chrome behavior or canonical viewer-event bytes.
    ///
    /// A refused viewer input is recorded as a not-delivered notice of its
    /// instance (FB-13) before the error is returned, so no refusal is silent.
    /// Viewer input is scoped to the worker it names, else the active one;
    /// [`Self::route_input_for`] routes it against an explicit worker instead.
    pub fn route_input(&mut self, input: ShellInput) -> Result<InputRoute, DeckInputError> {
        match input {
            ShellInput::Chrome(chrome) => self.route_chrome(chrome),
            ShellInput::Viewer(viewer) => {
                let worker = viewer
                    .worker()
                    .or(self.active_worker.as_ref())
                    .cloned()
                    .ok_or(DeckInputError::AbsentTarget)?;
                self.route_viewer_for(&worker, viewer)
            }
        }
    }

    /// Routes one input with viewer events scoped to `worker`.
    ///
    /// Device-local chrome commands remain deck-wide and route exactly as
    /// [`Self::route_input`] routes them. A viewer event validates against
    /// `worker`'s link, directory, and viewed content, and any refusal notice
    /// is recorded on that worker, never on whichever worker happens to be
    /// active. This keeps concurrent worker sessions from routing one
    /// session's input against another worker's state.
    pub fn route_input_for(
        &mut self,
        worker: &WorkerId,
        input: ShellInput,
    ) -> Result<InputRoute, DeckInputError> {
        match input {
            ShellInput::Chrome(chrome) => self.route_chrome(chrome),
            ShellInput::Viewer(viewer) => self.route_viewer_for(worker, viewer),
        }
    }

    fn route_viewer_for(
        &mut self,
        worker: &WorkerId,
        viewer: ViewerInput,
    ) -> Result<InputRoute, DeckInputError> {
        let instance = viewer.instance().clone();
        let label = input_label(&viewer);
        let class_token = viewer.event().class_token();
        let routed = self.route_viewer(worker, viewer);
        if let Err(error) = &routed
            && let Some(model) = self.workers.get_mut(worker)
            && model.directory.contains_key(&instance)
        {
            model.record_notice(&instance, notice_kind(error), label, Some(class_token));
        }
        routed
    }

    fn route_chrome(&mut self, chrome: ChromeInput) -> Result<InputRoute, DeckInputError> {
        match &chrome {
            ChromeInput::SelectWorker(id) => {
                self.select_worker(id)
                    .map_err(|_| DeckInputError::UnknownChromeTarget)?;
            }
            ChromeInput::DismissNotice { instance } => {
                if let Some(worker) = self.active_mut() {
                    worker.notices.remove(instance);
                }
            }
            ChromeInput::FocusPlacement { placement_id } => {
                let worker = self
                    .active_mut()
                    .ok_or(DeckInputError::UnknownChromeTarget)?;
                let instance = find_placement(&worker.workspace, placement_id)
                    .ok_or(DeckInputError::UnknownChromeTarget)?;
                worker.focus = FocusContext::new(Some(placement_id.clone()), Some(instance));
            }
            other => self.route_local_chrome(other)?,
        }
        Ok(InputRoute::Chrome(chrome))
    }

    /// Routes the device-local dialogs, submissions, and session commands.
    fn route_local_chrome(&mut self, chrome: &ChromeInput) -> Result<(), DeckInputError> {
        if let Some(result) = self.route_session_chrome(chrome) {
            return result;
        }
        if let Some(result) = self.route_context_chrome(chrome) {
            return result;
        }
        match chrome {
            // Opening and closing are device-local (FR-9) and mutate at once.
            // Opening clears the last error but preserves an in-flight
            // submission, so both entries open the identical dialog (AW-3)
            // and a reopen while waiting keeps the waiting state (AW-21).
            ChromeInput::OpenAddWorker => {
                self.add_worker = AddWorkerState::Dialog { error: None };
            }
            ChromeInput::CloseAddWorker => {
                self.add_worker = AddWorkerState::Closed;
            }
            // Submission and copy only route through to the host while their
            // surface is actually presented: the model never parses payloads,
            // never validates, and never mutates optimistically (AW-8 pins
            // nothing until the host reports). The first routed submission
            // marks the in-flight state and clears any prior error; a second
            // submit while in flight is refused even after close and reopen.
            ChromeInput::SubmitAddWorkerPayload { .. } => {
                if !matches!(self.add_worker, AddWorkerState::Dialog { .. }) {
                    return Err(DeckInputError::UnknownChromeTarget);
                }
                if self.add_worker_pending {
                    return Err(DeckInputError::Busy);
                }
                if let AddWorkerState::Dialog { error } = &mut self.add_worker {
                    *error = None;
                }
                self.add_worker_pending = true;
            }
            ChromeInput::CopyAddWorkerDeckPayload => {
                if !matches!(self.add_worker, AddWorkerState::Result { .. }) {
                    return Err(DeckInputError::UnknownChromeTarget);
                }
            }
            // Project-create dialog routing and submit gating (PS-22..PS-27).
            ChromeInput::OpenProjectCreate => self.open_project_create()?,
            ChromeInput::CloseProjectCreate => self.close_project_create(),
            ChromeInput::SubmitProjectCreate(_) => self.gate_project_create_submit()?,
            ChromeInput::OpenAppPicker(target) => self.open_app_picker(target.clone())?,
            ChromeInput::CloseAppPicker => self.close_app_picker(),
            ChromeInput::SubmitAppPickerEntry { app } => self.gate_app_picker_submit(app)?,
            _ => {}
        }
        Ok(())
    }

    /// Routes the session create and selection chrome commands.
    fn route_session_chrome(&mut self, chrome: &ChromeInput) -> Option<Result<(), DeckInputError>> {
        match chrome {
            ChromeInput::SubmitSessionCreate { worker, project } => {
                Some(self.gate_session_create_submit(worker, project))
            }
            ChromeInput::SelectSession { worker, session_id } => {
                Some(self.select_session(worker, session_id))
            }
            ChromeInput::SelectTab { worker, tab_id } => Some(self.select_tab(worker, tab_id)),
            _ => None,
        }
    }

    /// Routes the rename prompt and destructive confirmation chrome commands.
    fn route_context_chrome(&mut self, chrome: &ChromeInput) -> Option<Result<(), DeckInputError>> {
        match chrome {
            ChromeInput::OpenRename(target) => Some(self.open_rename(target.clone())),
            ChromeInput::CloseRename => {
                self.close_rename();
                Some(Ok(()))
            }
            ChromeInput::SubmitRename { .. } => Some(self.gate_rename_submit()),
            ChromeInput::OpenDestructiveConfirm(target) => {
                Some(self.open_destructive_confirm(target.clone()))
            }
            ChromeInput::CloseDestructiveConfirm => {
                self.close_destructive_confirm();
                Some(Ok(()))
            }
            ChromeInput::SubmitDestructiveConfirm => Some(self.gate_destructive_confirm_submit()),
            _ => None,
        }
    }

    fn route_viewer(
        &self,
        worker: &WorkerId,
        input: ViewerInput,
    ) -> Result<InputRoute, DeckInputError> {
        let worker = self
            .workers
            .get(worker)
            .ok_or(DeckInputError::AbsentTarget)?;
        if !worker.config.link().usable() {
            return Err(DeckInputError::LinkUnusable);
        }
        let record = worker
            .directory
            .get(input.instance())
            .ok_or(DeckInputError::InstanceNotLive)?;
        if !record.phase().live() {
            return Err(DeckInputError::InstanceNotLive);
        }
        let viewer = worker
            .viewers
            .get(input.instance())
            .ok_or(DeckInputError::AbsentTarget)?;
        if viewer.input_blocked {
            return Err(DeckInputError::NoAcceptedTree);
        }
        let tree = viewer
            .baseline
            .as_ref()
            .ok_or(DeckInputError::NoAcceptedTree)?;
        let nodes = project_surface(tree, input.surface()).map_err(DeckInputError::Tree)?;
        // An input may only target what actually renders: extension fragments
        // that are focus-ineligible, undeclared, or shape-invalid render as
        // absent, so their nodes are absent input targets.
        if input.surface() != ShellSurface::Main {
            if !worker.eligible(input.instance(), record) || !declares(record, input.surface()) {
                return Err(DeckInputError::AbsentTarget);
            }
            if valid_fragment(nodes.clone(), input.surface()).is_none() {
                return Err(DeckInputError::AbsentTarget);
            }
        }
        let node = nodes
            .iter()
            .find(|node| node.key == input.key())
            .ok_or(DeckInputError::AbsentTarget)?;
        validate_widget_event(&node.widget, input.event())?;
        let record = InputEventRecord {
            key: input.key().to_owned(),
            event: input.event().clone(),
        };
        validate_event(&record).map_err(DeckInputError::InvalidEvent)?;
        Ok(InputRoute::Viewer {
            instance: input.instance().clone(),
            bytes: encode_event(&record),
        })
    }
}
