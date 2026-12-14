//! Session-create routing and host outcome reports (PS-13..PS-15,
//! PS-37..PS-49).

use super::{DeckModel, WorkerModel};
use crate::error::DeckInputError;
use crate::session_create::SessionCreateFrame;
use crate::types::WorkerId;

/// Stable code of PS-43 for a session create refused on an unusable link.
pub(crate) const SESSION_OFFLINE_CODE: &str = "session.offline";

impl WorkerModel {
    /// Records one terminal outcome for an in-flight session create.
    ///
    /// A late or duplicate outcome for a settled create is dropped (PS-48).
    /// A failed outcome records its code only while the project still exists
    /// in the confirmed `/projects` map (PS-44, PS-49).
    pub(super) fn finish_session_create(
        &mut self,
        project: &str,
        outcome: Result<(), &'static str>,
    ) {
        let pending = self
            .session_creates
            .get(project)
            .is_some_and(SessionCreateFrame::pending);
        if !pending {
            return;
        }
        match outcome {
            Ok(()) => {
                self.session_creates.remove(project);
            }
            Err(code) if self.projects.contains_key(project) => {
                self.session_creates
                    .insert(project.to_owned(), SessionCreateFrame::failed(code));
            }
            Err(_) => {
                self.session_creates.remove(project);
            }
        }
    }
}

impl DeckModel {
    /// Gates one `+ Session` submission of `worker` and `project` (PS-38,
    /// PS-41..PS-43).
    ///
    /// An unknown worker or unconfirmed/absent project names no row to
    /// create under. A second submission while the project's create is in
    /// flight is `Busy`. An unusable link records `session.offline` and is
    /// refused before any call starts.
    pub(super) fn gate_session_create_submit(
        &mut self,
        worker: &WorkerId,
        project: &str,
    ) -> Result<(), DeckInputError> {
        let model = self
            .workers
            .get_mut(worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        if !model.projects.contains_key(project) {
            return Err(DeckInputError::UnknownChromeTarget);
        }
        if model
            .session_creates
            .get(project)
            .is_some_and(SessionCreateFrame::pending)
        {
            return Err(DeckInputError::Busy);
        }
        if !model.config.link().usable() {
            model.session_creates.insert(
                project.to_owned(),
                SessionCreateFrame::failed(SESSION_OFFLINE_CODE),
            );
            return Err(DeckInputError::LinkUnusable);
        }
        model
            .session_creates
            .insert(project.to_owned(), SessionCreateFrame::pending_state());
        Ok(())
    }

    /// Reports a stable failure code for the in-flight session create of
    /// `worker` and `project` (PS-44, PS-45).
    ///
    /// A late error for a settled create is dropped (PS-48); only this
    /// worker's project entry changes.
    pub fn report_session_create_error(
        &mut self,
        worker: &WorkerId,
        project: &str,
        code: &'static str,
    ) {
        if let Some(model) = self.workers.get_mut(worker) {
            model.finish_session_create(project, Err(code));
        }
    }

    /// Reports a confirmed `ok` outcome of `worker`'s in-flight session
    /// create for `project` (PS-47).
    ///
    /// The waiting state clears; no session row is inserted because rows
    /// come only from the confirmed `/workspace` replica (PS-15).
    pub fn report_session_create_succeeded(&mut self, worker: &WorkerId, project: &str) {
        if let Some(model) = self.workers.get_mut(worker) {
            model.finish_session_create(project, Ok(()));
        }
    }
}
