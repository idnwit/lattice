//! Input routing: chrome commands, viewer events, and refusal notices.

use lattice_input_events::{InputEventRecord, encode_event, validate_event};

use super::DeckModel;
use crate::error::DeckInputError;
use crate::input::{ChromeInput, InputRoute, ShellInput, ViewerInput};
use crate::notice::{input_label, notice_kind};
use crate::surface::{
    declares, find_placement, project_surface, valid_fragment, validate_widget_event,
};
use crate::types::{FocusContext, ShellSurface};

impl DeckModel {
    /// Routes input either to chrome behavior or canonical viewer-event bytes.
    ///
    /// A refused viewer input is recorded as a not-delivered notice of its
    /// instance (FB-13) before the error is returned, so no refusal is silent.
    pub fn route_input(&mut self, input: ShellInput) -> Result<InputRoute, DeckInputError> {
        match input {
            ShellInput::Chrome(chrome) => self.route_chrome(chrome),
            ShellInput::Viewer(viewer) => {
                let instance = viewer.instance().clone();
                let label = input_label(&viewer);
                let routed = self.route_viewer(viewer);
                if let Err(error) = &routed
                    && let Some(worker) = self.active_mut()
                    && worker.directory.contains_key(&instance)
                {
                    worker.record_notice(&instance, notice_kind(error), label);
                }
                routed
            }
        }
    }

    fn route_chrome(&mut self, chrome: ChromeInput) -> Result<InputRoute, DeckInputError> {
        match &chrome {
            ChromeInput::SelectWorker(id) => {
                if !self.workers.contains_key(id) {
                    return Err(DeckInputError::UnknownChromeTarget);
                }
                self.active_worker = Some(id.clone());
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
            // Opening and closing are device-local (FR-9) and mutate at once.
            // Opening always resets to an idle dialog: both entries open the
            // identical dialog (AW-3) and a reopen carries no stale error.
            ChromeInput::OpenAddWorker => {
                self.add_worker = super::AddWorkerState::Dialog { error: None };
            }
            ChromeInput::CloseAddWorker => {
                self.add_worker = super::AddWorkerState::Closed;
            }
            // Submission and copy only route through to the host while their
            // surface is actually presented: the model never parses payloads,
            // never validates, and never mutates optimistically (AW-8 pins
            // nothing until the host reports).
            ChromeInput::SubmitAddWorkerPayload { .. } => {
                if !matches!(self.add_worker, super::AddWorkerState::Dialog { .. }) {
                    return Err(DeckInputError::UnknownChromeTarget);
                }
            }
            ChromeInput::CopyAddWorkerDeckPayload => {
                if !matches!(self.add_worker, super::AddWorkerState::Result { .. }) {
                    return Err(DeckInputError::UnknownChromeTarget);
                }
            }
        }
        Ok(InputRoute::Chrome(chrome))
    }

    fn route_viewer(&self, input: ViewerInput) -> Result<InputRoute, DeckInputError> {
        let worker = self.active().ok_or(DeckInputError::AbsentTarget)?;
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
