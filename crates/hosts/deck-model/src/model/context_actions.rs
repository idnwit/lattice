//! Device-local rename prompt and destructive confirmation routing and outcome
//! reporting (`docs/specs/ui/07-projects-actions.md`, PSA-5..PSA-17).

use super::{DeckModel, WorkerModel};
use crate::context_actions::{
    DestructiveConfirmState, DestructiveTarget, RenameState, RenameTarget,
};
use crate::error::DeckInputError;
use crate::types::WorkerId;

fn project_label(model: &WorkerModel, id: &str) -> Option<String> {
    model.projects.get(id).map(|project| project.name.clone())
}

fn session_label(model: &WorkerModel, id: &str) -> Option<String> {
    model
        .workspace
        .sessions
        .iter()
        .find(|session| session.id == id)
        .map(|session| session.title.clone())
}

fn tab_label(model: &WorkerModel, id: &str) -> Option<String> {
    model
        .workspace
        .sessions
        .iter()
        .flat_map(|session| &session.tabs)
        .find(|tab| tab.id == id)
        .map(|tab| tab.title.clone())
}

fn rename_target_label(model: &WorkerModel, target: &RenameTarget) -> Option<String> {
    match target {
        RenameTarget::Project { id } => project_label(model, id),
        RenameTarget::Session { id } => session_label(model, id),
        RenameTarget::Tab { id } => tab_label(model, id),
    }
}

fn destructive_target_label(model: &WorkerModel, target: &DestructiveTarget) -> Option<String> {
    match target {
        DestructiveTarget::Project { id } => project_label(model, id),
        DestructiveTarget::Session { id } => session_label(model, id),
        DestructiveTarget::Tab { id } | DestructiveTarget::TabKill { id } => tab_label(model, id),
    }
}

impl DeckModel {
    /// Opens the device-local rename prompt for `target` on the active worker
    /// (PSA-5, WS-56).
    ///
    /// Synthetic project rows are absent from confirmed `/projects`, so opening
    /// rename on them is refused (PSA-2). Reopening the already-open target on
    /// the same worker preserves its dialog state.
    pub(super) fn open_rename(&mut self, target: RenameTarget) -> Result<(), DeckInputError> {
        let worker = self
            .active_worker
            .clone()
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let model = self
            .workers
            .get(&worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let initial_name =
            rename_target_label(model, &target).ok_or(DeckInputError::UnknownChromeTarget)?;
        if let RenameState::Dialog {
            worker: open_worker,
            target: open_target,
            ..
        } = &self.rename
            && open_worker == &worker
            && open_target == &target
        {
            return Ok(());
        }
        self.rename = RenameState::Dialog {
            worker,
            target,
            initial_name,
            error: None,
        };
        Ok(())
    }

    /// Closes the device-local rename prompt without sending an RPC or clearing
    /// any in-flight rename (PSA-7).
    pub(super) fn close_rename(&mut self) {
        self.rename = RenameState::Closed;
    }

    /// Gates one rename submission while the prompt is open (PSA-6, PSA-8, PSA-9).
    pub(super) fn gate_rename_submit(&mut self) -> Result<(), DeckInputError> {
        let (worker, target) = match &self.rename {
            RenameState::Dialog { worker, target, .. } => (worker.clone(), target.clone()),
            RenameState::Closed => return Err(DeckInputError::UnknownChromeTarget),
        };
        let key = (worker.clone(), target.clone());
        if self.rename_pending.contains(&key) {
            return Err(DeckInputError::Busy);
        }
        let usable = self
            .workers
            .get(&worker)
            .is_some_and(|model| model.config.link().usable());
        if !usable {
            self.set_rename_error(&worker, &target, Some(target.offline_code()));
            return Err(DeckInputError::LinkUnusable);
        }
        self.set_rename_error(&worker, &target, None);
        self.rename_pending.insert(key);
        Ok(())
    }

    fn set_rename_error(
        &mut self,
        worker: &WorkerId,
        target: &RenameTarget,
        code: Option<&'static str>,
    ) {
        if let RenameState::Dialog {
            worker: open_worker,
            target: open_target,
            error,
            ..
        } = &mut self.rename
            && open_worker == worker
            && open_target == target
        {
            *error = code;
        }
    }

    /// Reports a confirmed `ok` outcome of `worker`'s in-flight rename of
    /// `target` (PSA-10).
    ///
    /// Pending clears and a visible prompt for that worker and target closes;
    /// displayed labels update only from confirmed `/projects` or `/workspace`
    /// sync state.
    pub fn report_rename_succeeded(&mut self, worker: &WorkerId, target: &RenameTarget) {
        if !self
            .rename_pending
            .remove(&(worker.clone(), target.clone()))
        {
            return;
        }
        if let RenameState::Dialog {
            worker: open_worker,
            target: open_target,
            ..
        } = &self.rename
            && open_worker == worker
            && open_target == target
        {
            self.rename = RenameState::Closed;
        }
    }

    /// Reports a stable failure code for `worker`'s in-flight rename of
    /// `target` (PSA-11).
    ///
    /// Late reports for a settled rename are dropped; a visible prompt for that
    /// worker and target stays open with the inline code.
    pub fn report_rename_error(
        &mut self,
        worker: &WorkerId,
        target: &RenameTarget,
        code: &'static str,
    ) {
        if !self
            .rename_pending
            .remove(&(worker.clone(), target.clone()))
        {
            return;
        }
        self.set_rename_error(worker, target, Some(code));
    }

    /// Opens the destructive confirmation dialog for `target` on the active
    /// worker (PSA-12, WS-57).
    ///
    /// Synthetic project rows are absent from confirmed `/projects`, so opening
    /// delete on them is refused (PSA-2).
    pub(super) fn open_destructive_confirm(
        &mut self,
        target: DestructiveTarget,
    ) -> Result<(), DeckInputError> {
        let worker = self
            .active_worker
            .clone()
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let model = self
            .workers
            .get(&worker)
            .ok_or(DeckInputError::UnknownChromeTarget)?;
        let target_label =
            destructive_target_label(model, &target).ok_or(DeckInputError::UnknownChromeTarget)?;
        if let DestructiveConfirmState::Dialog {
            worker: open_worker,
            target: open_target,
            ..
        } = &self.destructive_confirm
            && open_worker == &worker
            && open_target == &target
        {
            return Ok(());
        }
        self.destructive_confirm = DestructiveConfirmState::Dialog {
            worker,
            target,
            target_label,
            error: None,
        };
        Ok(())
    }

    /// Closes the destructive confirmation dialog without cancelling an already
    /// sent call (PSA-14).
    pub(super) fn close_destructive_confirm(&mut self) {
        self.destructive_confirm = DestructiveConfirmState::Closed;
    }

    /// Gates one destructive confirmation submission while the dialog is open
    /// (PSA-13, PSA-16).
    pub(super) fn gate_destructive_confirm_submit(&mut self) -> Result<(), DeckInputError> {
        let (worker, target) = match &self.destructive_confirm {
            DestructiveConfirmState::Dialog { worker, target, .. } => {
                (worker.clone(), target.clone())
            }
            DestructiveConfirmState::Closed => return Err(DeckInputError::UnknownChromeTarget),
        };
        let key = (worker.clone(), target.clone());
        if self.destructive_pending.contains(&key) {
            return Err(DeckInputError::Busy);
        }
        let usable = self
            .workers
            .get(&worker)
            .is_some_and(|model| model.config.link().usable());
        if !usable {
            self.set_destructive_error(&worker, &target, Some(target.offline_code()));
            return Err(DeckInputError::LinkUnusable);
        }
        self.set_destructive_error(&worker, &target, None);
        self.destructive_pending.insert(key);
        Ok(())
    }

    fn set_destructive_error(
        &mut self,
        worker: &WorkerId,
        target: &DestructiveTarget,
        code: Option<&'static str>,
    ) {
        if let DestructiveConfirmState::Dialog {
            worker: open_worker,
            target: open_target,
            error,
            ..
        } = &mut self.destructive_confirm
            && open_worker == worker
            && open_target == target
        {
            *error = code;
        }
    }

    /// Reports a confirmed `ok` RPC outcome for `worker`'s destructive action on
    /// `target` (PSA-15).
    ///
    /// Per PSA-15, the confirmation dialog and pending state remain active until
    /// confirmed sync removal of `target` arrives (or clear immediately if
    /// confirmed state already removed `target`).
    pub fn report_destructive_succeeded(&mut self, worker: &WorkerId, target: &DestructiveTarget) {
        let key = (worker.clone(), target.clone());
        if !self.destructive_pending.contains(&key) {
            return;
        }
        self.set_destructive_error(worker, target, None);
        let still_present = self
            .workers
            .get(worker)
            .is_some_and(|model| destructive_target_label(model, target).is_some());
        if !still_present {
            self.destructive_pending.remove(&key);
            if let DestructiveConfirmState::Dialog {
                worker: open_worker,
                target: open_target,
                ..
            } = &self.destructive_confirm
                && open_worker == worker
                && open_target == target
            {
                self.destructive_confirm = DestructiveConfirmState::Closed;
            }
        }
    }

    /// Reports a stable failure code for `worker`'s destructive action on
    /// `target` (PSA-16).
    ///
    /// Late reports for a settled action are dropped; a visible dialog for
    /// that worker and target stays open with the inline code.
    pub fn report_destructive_error(
        &mut self,
        worker: &WorkerId,
        target: &DestructiveTarget,
        code: &'static str,
    ) {
        if !self
            .destructive_pending
            .remove(&(worker.clone(), target.clone()))
        {
            return;
        }
        self.set_destructive_error(worker, target, Some(code));
    }

    /// Reconciles destructive confirmations after confirmed `/projects`
    /// (`project_scope = true`) or `/workspace` (`project_scope = false`)
    /// ingestion (PSA-15).
    pub(super) fn reconcile_destructive(&mut self, worker: &WorkerId, project_scope: bool) {
        let Some(model) = self.workers.get(worker) else {
            return;
        };
        let in_scope = |target: &DestructiveTarget| {
            matches!(target, DestructiveTarget::Project { .. }) == project_scope
        };
        self.destructive_pending.retain(|(owner, target)| {
            owner != worker
                || !in_scope(target)
                || destructive_target_label(model, target).is_some()
        });
        if let DestructiveConfirmState::Dialog {
            worker: open_worker,
            target,
            target_label,
            ..
        } = &mut self.destructive_confirm
            && open_worker == worker
            && in_scope(target)
        {
            match destructive_target_label(model, target) {
                Some(label) => *target_label = label,
                None => self.destructive_confirm = DestructiveConfirmState::Closed,
            }
        }
    }
}
