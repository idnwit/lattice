//! Outcomes reported by the deck host: failed intents and unavailable viewers.

use std::time::Instant;

use lattice_workspace::InstanceId;

use super::DeckModel;
use crate::add_worker::{AddWorkerFrame, AddWorkerPhase};
use crate::error::DeckModelError;
use crate::notice::NoticeKind;
use crate::project_create::ProjectCreateState;
use crate::types::WorkerId;

impl DeckModel {
    /// Reports the stable error code of the attempt in flight (AW-8, AW-16).
    ///
    /// The code is opaque: the model never distinguishes or interprets it. A
    /// closed dialog is left closed because dismissal is final.
    pub fn report_add_worker_error(&mut self, code: &'static str) {
        if let Some(phase) = self.add_worker.phase_mut() {
            *phase = AddWorkerPhase::Failed { code };
        }
    }

    /// Names the worker of the attempt in flight (AW-10).
    pub fn report_add_worker_connecting(&mut self, title: impl Into<String>) {
        if let Some(AddWorkerPhase::Connecting { worker_title, .. }) = self.add_worker.phase_mut() {
            *worker_title = title.into();
        }
    }

    /// Reports when the attempt in flight is given up (AW-10). The host owns
    /// the clock.
    pub fn report_add_worker_deadline(&mut self, until: Instant) {
        if let Some(AddWorkerPhase::Connecting { deadline, .. }) = self.add_worker.phase_mut() {
            *deadline = Some(until);
        }
    }

    /// Closes the dialog and selects `worker`, which the host has just put in
    /// the rail (AW-13, AW-14).
    ///
    /// # Errors
    ///
    /// An unknown worker; the dialog stays as it was.
    pub fn report_add_worker_paired(&mut self, worker: &WorkerId) -> Result<(), DeckModelError> {
        self.select_worker(worker)?;
        self.add_worker = AddWorkerFrame::Closed;
        Ok(())
    }

    /// Reports the stable error code of one failed project-create submission
    /// of `worker` (PS-12, PS-28 .. PS-30, PS-34, PS-35).
    ///
    /// The code is opaque: it may be a worker `ProjectError` mapping or a
    /// conservative host class, and the model never interprets it. Only
    /// `worker`'s in-flight state clears. A visible dialog bound to `worker`
    /// stays open and carries the code; a closed dialog or a dialog bound to
    /// another worker is left unchanged and drops the code. Host contract:
    /// at most one project create per worker is in flight.
    pub fn report_project_create_error(&mut self, worker: &WorkerId, code: &'static str) {
        self.project_create_pending.remove(worker);
        if let ProjectCreateState::Dialog {
            worker: dialog_worker,
            error,
            ..
        } = &mut self.project_create
            && dialog_worker == worker
        {
            *error = Some(code);
        }
    }

    /// Reports a confirmed `ok` outcome of `worker`'s in-flight project create.
    ///
    /// Only `worker`'s in-flight state clears and only its visible dialog
    /// closes; another worker's dialog and pending create are untouched
    /// (PS-31, PS-35). No project row is added because rows come only from
    /// the confirmed `/projects` replica (PS-11, PJ-32).
    pub fn report_project_create_succeeded(&mut self, worker: &WorkerId) {
        self.project_create_pending.remove(worker);
        if let ProjectCreateState::Dialog {
            worker: dialog_worker,
            ..
        } = &self.project_create
            && dialog_worker == worker
        {
            self.project_create = ProjectCreateState::Closed;
        }
    }

    /// Records one not-delivered refusal reported by the host, such as a
    /// failed app intent (FB-24, FB-25).
    ///
    /// The refusal joins the instance's input-refusal notice with `code` and
    /// `label`, exactly like a refused input; it changes no shown content
    /// (FB-26).
    ///
    /// # Errors
    ///
    /// An unknown worker, or an instance absent from its directory.
    pub fn record_refusal(
        &mut self,
        worker: &WorkerId,
        instance: &InstanceId,
        code: &'static str,
        label: &str,
    ) -> Result<(), DeckModelError> {
        let worker = self.worker_mut(worker)?;
        if !worker.directory.contains_key(instance) {
            return Err(DeckModelError::UnknownInstance);
        }
        worker.record_notice(
            instance,
            NoticeKind::Refused { code },
            label.to_owned(),
            None,
        );
        Ok(())
    }

    /// Records one refused or dropped input event with its IE-60 class token.
    ///
    /// The refusal joins the instance's input-refusal notice with `code`,
    /// `label`, and `class_token`, and changes no shown content (FB-26).
    ///
    /// # Errors
    ///
    /// An unknown worker, or an instance absent from its directory.
    pub fn record_input_refusal(
        &mut self,
        worker: &WorkerId,
        instance: &InstanceId,
        code: &'static str,
        label: &str,
        class_token: &'static str,
    ) -> Result<(), DeckModelError> {
        let worker = self.worker_mut(worker)?;
        if !worker.directory.contains_key(instance) {
            return Err(DeckModelError::UnknownInstance);
        }
        worker.record_notice(
            instance,
            NoticeKind::Refused { code },
            label.to_owned(),
            Some(class_token),
        );
        Ok(())
    }

    /// Marks whether this deck has no usable viewer for one instance: none in
    /// its table (PP-46, PP-48), or a viewer failure (WR-49).
    ///
    /// An unavailable viewer renders the unavailable placeholder in place of
    /// any tree until it is cleared or an accepted tree arrives.
    ///
    /// # Errors
    ///
    /// An unknown worker, or an instance absent from its directory.
    pub fn set_viewer_unavailable(
        &mut self,
        worker: &WorkerId,
        instance: &InstanceId,
        unavailable: bool,
    ) -> Result<(), DeckModelError> {
        let worker = self.worker_mut(worker)?;
        if !worker.directory.contains_key(instance) {
            return Err(DeckModelError::UnknownInstance);
        }
        worker
            .viewers
            .entry(instance.clone())
            .or_default()
            .unavailable = unavailable;
        Ok(())
    }
}
