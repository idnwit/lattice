//! Outcomes reported by the deck host: failed intents and unavailable viewers.

use lattice_workspace::InstanceId;

use super::{AddWorkerState, DeckModel};
use crate::error::DeckModelError;
use crate::notice::NoticeKind;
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
        worker.record_notice(instance, NoticeKind::Refused { code }, label.to_owned());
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
