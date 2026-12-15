//! Pane close, kill, replacement failure retention, and pending-close retry
//! (IM-12, IR-13 to IR-18, IDR-12, IDR-13, IDR-20, PR-29 to PR-31).

use lattice_app_package::InstanceMode;
use lattice_workspace::{InstanceId, instance_state_stream_name};

use crate::directory::InstancePhase;
use crate::error::{AppHostError, CloseError};
use crate::process::PaneCloseMode;
use crate::reconcile::{CloseRefusal, HostAction, plan_last_placement_closed};
use crate::slot::InstanceSlot;

use super::{AppHost, PendingClose};

impl AppHost {
    /// Closes a pane-mode instance whose last placement closed (IM-12).
    ///
    /// Process-using instances enter `closing` and wait for the runtime's
    /// daemon close/wait/drop before their directory record disappears.
    ///
    /// # Errors
    ///
    /// The creation-fact store write or `/instances` commit failed; the
    /// store and directory are then unchanged (IDR-12, IDR-13).
    pub fn last_placement_closed(
        &mut self,
        iid: &InstanceId,
    ) -> Result<Option<HostAction>, AppHostError> {
        let Some(action) = plan_last_placement_closed(&self.actual_instances(), iid) else {
            return Ok(None);
        };
        if let Err(error) = self.close_instance(iid) {
            self.pending_closes
                .insert(iid.as_str().to_owned(), PendingClose::LastPlacement);
            return Err(error);
        }
        Ok(Some(action))
    }

    /// Retries every pending close whose earlier store write or directory
    /// commit failed; a last-placement close whose instance still has a
    /// placement is cancelled (IM-12, IDR-23), while an explicit finish
    /// close is always retried (IR-17). Returns how many closes remain.
    pub fn retry_pending_closes(&mut self, is_attached: impl Fn(&InstanceId) -> bool) -> usize {
        let pending: Vec<(InstanceId, PendingClose)> = self
            .pending_closes
            .iter()
            .filter_map(|(iid, reason)| InstanceId::new(iid).map(|id| (id, *reason)))
            .collect();
        let mut remaining: usize = 0;
        for (iid, reason) in pending {
            self.pending_closes.remove(iid.as_str());
            if reason == PendingClose::LastPlacement && is_attached(&iid) {
                continue;
            }
            let failed = match reason {
                PendingClose::Finish => self.finish_close(&iid).err(),
                PendingClose::LastPlacement => self.close_instance(&iid).err(),
            };
            if let Some(error) = failed {
                self.host_error = Some(error);
                self.pending_closes.insert(iid.as_str().to_owned(), reason);
                remaining = remaining.saturating_add(1);
            }
        }
        remaining
    }

    /// Whether any failed close awaits a retry (IDR-20).
    pub fn has_pending_closes(&self) -> bool {
        !self.pending_closes.is_empty()
    }

    /// Commits a graceful explicit close of one pane-mode instance (IR-13,
    /// IR-16), queueing daemon close/wait/drop for process-using instances.
    pub fn begin_pane_close(&mut self, iid: &str) -> Result<InstanceId, CloseError> {
        self.begin_pane_close_with_mode(iid, PaneCloseMode::Close)
    }

    /// Commits an explicit kill of one pane-mode instance (PR-31), queueing
    /// daemon kill/wait/drop for process-using instances.
    pub fn begin_pane_kill(&mut self, iid: &str) -> Result<InstanceId, CloseError> {
        self.begin_pane_close_with_mode(iid, PaneCloseMode::Kill)
    }

    /// Commits phase `closing` with `mode` for one pane-mode instance.
    pub fn begin_pane_close_with_mode(
        &mut self,
        iid: &str,
        mode: PaneCloseMode,
    ) -> Result<InstanceId, CloseError> {
        let unknown = CloseError::Refused(CloseRefusal::UnknownInstance);
        let iid = InstanceId::new(iid).ok_or_else(|| unknown.clone())?;
        let key = iid.as_str();
        let Some(slot) = self.instances.get(key) else {
            return Err(unknown);
        };
        if slot.shape.mode != InstanceMode::Pane {
            return Err(CloseError::Refused(CloseRefusal::NotPaneMode));
        }
        if slot.phase == InstancePhase::Closing {
            let process_using = slot.process_using;
            let upgrade =
                mode == PaneCloseMode::Kill && slot.closing_mode != Some(PaneCloseMode::Kill);
            if upgrade {
                if let Some(slot) = self.instances.get_mut(key) {
                    slot.closing_mode = Some(PaneCloseMode::Kill);
                }
                if process_using {
                    self.pending_proc_closes
                        .push_back((key.to_owned(), PaneCloseMode::Kill));
                }
            }
            return Ok(iid);
        }
        self.remove_pane_fact(&iid).map_err(CloseError::Host)?;
        if let Err(error) = self.mark_closing(&iid) {
            if let Err(rollback) = self.rollback_persisted_facts() {
                return Err(CloseError::Host(rollback));
            }
            return Err(CloseError::Host(AppHostError::Owner(error)));
        }
        self.queue_process_close(key, mode);
        Ok(iid)
    }

    /// Completes a close once daemon close/wait/drop is done: commits the
    /// record removal, retires the runner and state-stream incarnation
    /// (IR-17, ID-5, SP-104), and queues placement pruning. Does nothing
    /// unless the instance is `closing`.
    ///
    /// # Errors
    ///
    /// The removal `/instances` commit failed; the closing slot and stream
    /// stay consistent with the unchanged directory.
    pub fn finish_close(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let closing = self
            .instances
            .get(iid.as_str())
            .is_some_and(|slot| slot.phase == InstancePhase::Closing);
        if !closing {
            return Ok(());
        }
        if let Err(error) = self.commit_removal(iid) {
            let error = AppHostError::Owner(error);
            self.pending_closes
                .insert(iid.as_str().to_owned(), PendingClose::Finish);
            self.host_error = Some(error.clone());
            return Err(error);
        }
        self.retire_instance(iid);
        Ok(())
    }

    /// Starts or culminates a process-using close: commits closing, queues
    /// daemon close/wait/drop, and leaves removal to [`Self::finish_close`].
    ///
    /// A failed fact deletion leaves both the store and the instance
    /// unchanged (IDR-12). If neither the `closing` commit nor the removal
    /// commit succeeded, the fact deletion is rolled back and the commit
    /// error returned, keeping the slot and stream unchanged (IDR-13).
    pub(super) fn close_instance(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let Some(slot) = self.instances.get(iid.as_str()) else {
            return Ok(());
        };
        if slot.process_using {
            return self.close_process_instance(iid);
        }
        let was_closing = slot.phase == InstancePhase::Closing;
        let pane = slot.shape.mode == InstanceMode::Pane;
        let mut closing_committed = was_closing;
        let mut fact_deleted = false;
        if !was_closing {
            self.remove_pane_fact(iid)?;
            fact_deleted = pane;
            if self.mark_closing(iid).is_ok() {
                closing_committed = true;
            }
        }
        if let Err(error) = self.commit_removal(iid) {
            if !closing_committed
                && fact_deleted
                && let Err(rollback) = self.rollback_persisted_facts()
            {
                return Err(rollback);
            }
            return Err(AppHostError::Owner(error));
        }
        self.retire_instance(iid);
        Ok(())
    }

    fn close_process_instance(&mut self, iid: &InstanceId) -> Result<(), AppHostError> {
        let Some(slot) = self.instances.get(iid.as_str()) else {
            return Ok(());
        };
        if slot.phase == InstancePhase::Closing {
            if slot.closing_mode.is_none() {
                self.queue_process_close(iid.as_str(), PaneCloseMode::Close);
            }
            return Ok(());
        }
        self.remove_pane_fact(iid)?;
        if let Err(error) = self.mark_closing(iid) {
            self.rollback_persisted_facts()?;
            return Err(AppHostError::Owner(error));
        }
        self.queue_process_close(iid.as_str(), PaneCloseMode::Close);
        Ok(())
    }

    fn queue_process_close(&mut self, key: &str, mode: PaneCloseMode) {
        let process_using = if let Some(slot) = self.instances.get_mut(key) {
            if !slot.process_using {
                false
            } else {
                slot.closing_mode = Some(mode);
                true
            }
        } else {
            false
        };
        if process_using {
            self.pending_proc_closes.push_back((key.to_owned(), mode));
        }
    }

    /// Commits phase `closing` for a present instance, then marks the slot,
    /// so a failed commit leaves the slot and the record unchanged (IR-16).
    /// An instance already `closing` commits nothing (IR-18).
    pub(super) fn mark_closing(
        &mut self,
        iid: &InstanceId,
    ) -> Result<(), lattice_sync_owner::OwnerError> {
        let key = iid.as_str();
        if self
            .instances
            .get(key)
            .is_none_or(|slot| slot.phase == InstancePhase::Closing)
        {
            return Ok(());
        }
        let projection = self.directory_projection_with(Some((key, InstancePhase::Closing)));
        self.commit_directory_projection(projection)?;
        if let Some(slot) = self.instances.get_mut(key) {
            slot.phase = InstancePhase::Closing;
        }
        Ok(())
    }

    /// Commits the directory projection without `iid` (ID-5).
    fn commit_removal(&mut self, iid: &InstanceId) -> Result<(), lattice_sync_owner::OwnerError> {
        let projection = self.directory_projection_without(iid.as_str());
        self.commit_directory_projection(projection)
    }

    /// Keeps the retired slot as `failed` when the replacement never
    /// committed its `starting` record, so the directory record that still
    /// names this `iid` always has an instance behind it.
    pub(super) fn keep_failed_after_replace(
        &mut self,
        iid: &InstanceId,
        mut previous: InstanceSlot,
    ) {
        previous.runner = None;
        previous.committed_state.clear();
        previous.phase = InstancePhase::Failed;
        self.instances.insert(iid.as_str().to_owned(), previous);
        if let Err(error) = self.commit_directory() {
            self.directory_error = Some(error);
        }
    }

    /// Drops the slot and its runner, retires the state stream incarnation,
    /// and queues workspace placement pruning (WSPC-43).
    pub(super) fn retire_instance(&mut self, iid: &InstanceId) {
        self.instances.remove(iid.as_str());
        self.owner.remove_stream(&instance_state_stream_name(iid));
        self.pending_placement_prunes
            .insert(iid.as_str().to_owned());
    }
}
