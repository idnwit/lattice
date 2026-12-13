//! Outcomes reported by the deck host: failed intents and unavailable viewers.

use lattice_workspace::InstanceId;

use super::DeckModel;
use crate::error::DeckModelError;
use crate::notice::NoticeKind;
use crate::types::WorkerId;

impl DeckModel {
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
