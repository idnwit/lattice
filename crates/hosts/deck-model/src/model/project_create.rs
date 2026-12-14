//! Create-project dialog routing: device-local open/close and submit gating.

use super::DeckModel;
use crate::error::DeckInputError;
use crate::project_create::ProjectCreateState;

impl DeckModel {
    /// Opens the create-project dialog for the active worker (PS-8, PS-9).
    ///
    /// An already open dialog keeps its worker binding and state untouched
    /// (PS-23, PS-33).
    pub(super) fn open_project_create(&mut self) -> Result<(), DeckInputError> {
        if matches!(self.project_create, ProjectCreateState::Dialog { .. }) {
            return Ok(());
        }
        let active = self.active().ok_or(DeckInputError::UnknownChromeTarget)?;
        self.project_create = ProjectCreateState::Dialog {
            worker: active.config.id().clone(),
            worker_title: active.config.title().to_owned(),
            error: None,
        };
        Ok(())
    }

    /// Closes the create-project dialog; device-local (FR-9).
    pub(super) fn close_project_create(&mut self) {
        self.project_create = ProjectCreateState::Closed;
    }

    /// Gates one create-project submission while the dialog is open (PS-25,
    /// PS-26, PS-34).
    pub(super) fn gate_project_create_submit(&mut self) -> Result<(), DeckInputError> {
        let worker = match &self.project_create {
            ProjectCreateState::Dialog { worker, .. } => worker.clone(),
            ProjectCreateState::Closed => return Err(DeckInputError::UnknownChromeTarget),
        };
        if self.project_create_pending.contains(&worker) {
            return Err(DeckInputError::Busy);
        }
        if let ProjectCreateState::Dialog { error, .. } = &mut self.project_create {
            *error = None;
        }
        self.project_create_pending.insert(worker);
        Ok(())
    }
}
