//! Outcomes reported by the deck host: failed intents and unavailable viewers.

use lattice_workspace::InstanceId;

use super::DeckModel;
use crate::add_worker::AddWorkerState;
use crate::error::DeckModelError;
use crate::notice::NoticeKind;
use crate::project_create::ProjectCreateState;
use crate::types::WorkerId;

impl DeckModel {
    /// Reports the stable error code of one rejected add-worker submission
    /// (AW-8, AW-16, AW-17, AW-18).
    ///
    /// The code is opaque: it may be a validation error class, a live-pin
    /// rejection, or the config error class of a failed pin persistence, and
    /// the model never distinguishes or interprets it. The report clears the
    /// in-flight state; a visible dialog stays open and carries the code,
    /// while a closed or result surface is left unchanged and drops the error
    /// because dismissal is device-local and final.
    ///
    /// Host contract: at most one add-worker submission is in flight.
    pub fn report_add_worker_error(&mut self, code: &'static str) {
        self.add_worker_pending = false;
        if let AddWorkerState::Dialog { error } = &mut self.add_worker {
            *error = Some(code);
        }
    }

    /// Reports one validated and pinned add-worker submission (AW-7) and
    /// opens the result surface.
    ///
    /// `worker_title` and `deck_payload` are presentation data only
    /// (AW-10, AW-12): the host owns validation, the pin write, live
    /// application, and the deck payload rendering; the model stores and
    /// projects them verbatim. The pin itself is host state — this setter
    /// never upserts a worker. AW-7 opens the result surface even when the
    /// user closed the dialog while the submission was in flight.
    ///
    /// Host contract: at most one add-worker submission is in flight because
    /// the model refuses any submit while one is in flight, including after
    /// close and reopen. The model carries no submission correlation token, so
    /// a host that permits concurrent submissions must serialize their reports
    /// itself.
    pub fn report_add_worker_pinned(
        &mut self,
        worker: WorkerId,
        worker_title: impl Into<String>,
        deck_payload: impl Into<String>,
    ) {
        self.add_worker_pending = false;
        self.add_worker = AddWorkerState::Result {
            worker,
            worker_title: worker_title.into(),
            deck_payload: deck_payload.into(),
        };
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
