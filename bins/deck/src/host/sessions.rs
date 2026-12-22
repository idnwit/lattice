//! Host side of session and tab actions: `workspace.session.{create,rename,kill}`
//! and `workspace.tab.{rename,close}` through the bound worker session's typed
//! platform RPC (`docs/specs/ui/07-projects.md`, `docs/specs/ui/07-projects-actions.md`,
//! `docs/specs/app_sdk/14-workspace-rpc.md`).

use std::task::Context as TaskContext;

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{DestructiveTarget, RenameTarget, WorkerId};
use lattice_deck_session::{CallReceiver, DeckTask, PlatformOutcome};
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::{
    SessionCreateRequest, SessionKillRequest, SessionRenameRequest, TabCloseRequest,
    TabKillRequest, TabRenameRequest, WorkspaceError,
};

use super::DeckHost;
use super::pending::{PendingCall, poll_map, take_ready, take_worker_keys};

/// Stable conservative code of PS-45/PS-46 and PSA-17 for an unknown
/// transport-class session outcome.
pub(super) const OUTCOME_UNKNOWN_CODE: &str = "session.outcome_unknown";

/// Stable code of PS-43 and PSA-17 for a session call refused on an unusable link.
pub(super) const OFFLINE_CODE: &str = "session.offline";

/// Stable conservative code of PSA-17 for an unknown transport-class tab outcome.
pub(super) const TAB_OUTCOME_UNKNOWN_CODE: &str = "tab.outcome_unknown";

/// Stable code of PSA-17 for a tab call refused on an unusable link.
pub(super) const TAB_OFFLINE_CODE: &str = "tab.offline";

/// Interim title of a session created from the project tree (PS-40).
pub(super) const SESSION_TITLE: &str = "Untitled";

/// Key of one in-flight session or tab rename, kill, or close call.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum WorkspaceActionKey {
    SessionRename(String),
    SessionKill(String),
    TabRename(String),
    TabClose(String),
    TabKill(String),
}

impl WorkspaceActionKey {
    const fn offline_code(&self) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => OFFLINE_CODE,
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => TAB_OFFLINE_CODE,
        }
    }

    const fn unknown_code(&self) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => OUTCOME_UNKNOWN_CODE,
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => TAB_OUTCOME_UNKNOWN_CODE,
        }
    }

    fn error_code(&self, error: WorkspaceError) -> &'static str {
        match self {
            Self::SessionRename(_) | Self::SessionKill(_) => session_action_error_code(error),
            Self::TabRename(_) | Self::TabClose(_) | Self::TabKill(_) => {
                tab_action_error_code(error)
            }
        }
    }

    fn report_error<C: ReliableConn>(
        &self,
        host: &mut DeckHost<C>,
        worker: &WorkerId,
        code: &'static str,
    ) {
        match self {
            Self::SessionRename(id) => {
                host.model.report_rename_error(
                    worker,
                    &RenameTarget::Session { id: id.clone() },
                    code,
                );
            }
            Self::TabRename(id) => {
                host.model
                    .report_rename_error(worker, &RenameTarget::Tab { id: id.clone() }, code);
            }
            Self::SessionKill(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::Session { id: id.clone() },
                    code,
                );
            }
            Self::TabClose(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::Tab { id: id.clone() },
                    code,
                );
            }
            Self::TabKill(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::TabKill { id: id.clone() },
                    code,
                );
            }
        }
    }

    fn report_ok<C: ReliableConn>(&self, host: &mut DeckHost<C>, worker: &WorkerId) {
        match self {
            Self::SessionRename(id) => {
                host.model
                    .report_rename_succeeded(worker, &RenameTarget::Session { id: id.clone() });
            }
            Self::TabRename(id) => {
                host.model
                    .report_rename_succeeded(worker, &RenameTarget::Tab { id: id.clone() });
            }
            Self::SessionKill(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::Session { id: id.clone() },
                );
            }
            Self::TabClose(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::Tab { id: id.clone() },
                );
            }
            Self::TabKill(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::TabKill { id: id.clone() },
                );
            }
        }
    }
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Sends one gated session create to `worker`'s bound session, or
    /// refuses it with `session.offline` when the link is unusable.
    pub(super) fn submit_session_create(
        &mut self,
        worker: WorkerId,
        project: String,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let started = self.link_of(&worker).is_some_and(|link| link.usable());
        let started = if started {
            self.workers.get_mut(&worker).and_then(|binding| {
                let session = binding.session.as_ref()?;
                let request = SessionCreateRequest {
                    project: project.clone(),
                    title: SESSION_TITLE.to_owned(),
                };
                Some(session.start_session_create(request))
            })
        } else {
            None
        };
        let Some((reply, task)) = started else {
            tracing::warn!(worker = %worker, code = OFFLINE_CODE, "session create refused");
            self.model
                .report_session_create_error(&worker, &project, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "session create submitted");
        cx.background_executor().spawn(task).detach();
        self.session_create
            .insert((worker, project), PendingCall::new(reply));
        Delivery::Accepted
    }

    /// Sends `workspace.session.rename` or `workspace.tab.rename` (PSA-6, WS-56).
    pub(super) fn submit_workspace_rename(
        &mut self,
        worker: WorkerId,
        target: RenameTarget,
        title: String,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let key = match target {
            RenameTarget::Session { id } => WorkspaceActionKey::SessionRename(id),
            RenameTarget::Tab { id } => WorkspaceActionKey::TabRename(id),
            RenameTarget::Project { .. } => return Delivery::Refused,
        };
        self.submit_workspace_action(worker, key, Some(title), cx)
    }

    /// Sends `workspace.session.kill`, `workspace.tab.close`, or
    /// `workspace.tab.kill` (PSA-13, WS-57, WS-60).
    pub(super) fn submit_workspace_destructive(
        &mut self,
        worker: WorkerId,
        target: DestructiveTarget,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let key = match target {
            DestructiveTarget::Session { id } => WorkspaceActionKey::SessionKill(id),
            DestructiveTarget::Tab { id } => WorkspaceActionKey::TabClose(id),
            DestructiveTarget::TabKill { id } => WorkspaceActionKey::TabKill(id),
            DestructiveTarget::Project { .. } => return Delivery::Refused,
        };
        self.submit_workspace_action(worker, key, None, cx)
    }

    fn submit_workspace_action(
        &mut self,
        worker: WorkerId,
        key: WorkspaceActionKey,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let usable = self.link_of(&worker).is_some_and(|link| link.usable());
        let started: Option<(CallReceiver<(), WorkspaceError>, DeckTask)> = if usable {
            self.workers.get(&worker).and_then(|binding| {
                let session = binding.session.as_ref()?;
                match (&key, title) {
                    (WorkspaceActionKey::SessionRename(id), Some(title)) => {
                        Some(session.start_session_rename(SessionRenameRequest {
                            session: id.clone(),
                            title,
                        }))
                    }
                    (WorkspaceActionKey::TabRename(id), Some(title)) => {
                        Some(session.start_tab_rename(TabRenameRequest {
                            tab: id.clone(),
                            title,
                        }))
                    }
                    (WorkspaceActionKey::SessionKill(id), None) => {
                        Some(session.start_session_kill(SessionKillRequest {
                            session: id.clone(),
                        }))
                    }
                    (WorkspaceActionKey::TabClose(id), None) => {
                        Some(session.start_tab_close(TabCloseRequest { tab: id.clone() }))
                    }
                    (WorkspaceActionKey::TabKill(id), None) => {
                        Some(session.start_tab_kill(TabKillRequest { tab: id.clone() }))
                    }
                    _ => None,
                }
            })
        } else {
            None
        };
        let Some((reply, task)) = started else {
            let code = key.offline_code();
            tracing::warn!(worker = %worker, code, "workspace action refused");
            key.report_error(self, &worker, code);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "workspace action submitted");
        cx.background_executor().spawn(task).detach();
        self.workspace_actions
            .insert((worker, key), PendingCall::new(reply));
        Delivery::Accepted
    }

    /// Polls the in-flight create receivers so the pump loop wakes on their
    /// outcomes. Returns whether any outcome is ready to consume.
    pub(super) fn poll_session_create(&mut self, task: &mut TaskContext<'_>) -> bool {
        poll_map(&mut self.session_create, task)
    }

    /// Polls in-flight session and tab rename, kill, and close receivers.
    pub(super) fn poll_workspace_actions(&mut self, task: &mut TaskContext<'_>) -> bool {
        poll_map(&mut self.workspace_actions, task)
    }

    /// Consumes every finished session-create outcome and reports it to the
    /// model, targeting only the worker and project that own each call.
    pub(super) fn finish_session_create(&mut self) -> bool {
        let ready = take_ready(&mut self.session_create);
        let changed = !ready.is_empty();
        for ((worker, project), outcome) in ready {
            let code = session_outcome_code(&outcome).unwrap_or(OUTCOME_UNKNOWN_CODE);
            match outcome {
                PlatformOutcome::Ok(_) => {
                    tracing::info!(worker = %worker, "session create confirmed");
                    self.model
                        .report_session_create_succeeded(&worker, &project);
                }
                PlatformOutcome::Rejected(_) => {
                    tracing::warn!(worker = %worker, code, "session create rejected");
                    self.model
                        .report_session_create_error(&worker, &project, code);
                }
                PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                    tracing::warn!(worker = %worker, code, "session create outcome unknown");
                    self.model
                        .report_session_create_error(&worker, &project, code);
                }
            }
        }
        changed
    }

    /// Consumes every finished session or tab rename, kill, and close outcome.
    pub(super) fn finish_workspace_actions(&mut self) -> bool {
        let ready = take_ready(&mut self.workspace_actions);
        let changed = !ready.is_empty();
        for ((worker, key), outcome) in ready {
            match outcome {
                PlatformOutcome::Ok(()) => {
                    tracing::info!(worker = %worker, "workspace action confirmed");
                    key.report_ok(self, &worker);
                }
                PlatformOutcome::Rejected(error) => {
                    let code = key.error_code(error);
                    tracing::warn!(worker = %worker, code, "workspace action rejected");
                    key.report_error(self, &worker, code);
                }
                PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                    let code = key.unknown_code();
                    tracing::warn!(worker = %worker, code, "workspace action outcome unknown");
                    key.report_error(self, &worker, code);
                }
            }
        }
        changed
    }

    /// Fails every in-flight session create of `worker` conservatively,
    /// dropping their receivers so pending never sticks.
    pub(super) fn fail_session_create_for(
        &mut self,
        worker: &WorkerId,
        code: &'static str,
    ) -> bool {
        let keys = take_worker_keys(&mut self.session_create, worker);
        if keys.is_empty() {
            return false;
        }
        for project in keys {
            tracing::warn!(worker = %worker, code, "session create outcome unknown");
            self.model
                .report_session_create_error(worker, &project, code);
        }
        true
    }

    /// Fails every in-flight session or tab rename, kill, and close of `worker`
    /// conservatively.
    pub(super) fn fail_workspace_actions_for(&mut self, worker: &WorkerId) -> bool {
        let keys = take_worker_keys(&mut self.workspace_actions, worker);
        if keys.is_empty() {
            return false;
        }
        for key in keys {
            let code = key.unknown_code();
            tracing::warn!(worker = %worker, code, "workspace action outcome unknown");
            key.report_error(self, worker, code);
        }
        true
    }
}

/// Stable error code of one typed `workspace.session.create` rejection
/// (07-projects.md create-session table).
fn session_error_code(error: WorkspaceError) -> &'static str {
    match error {
        WorkspaceError::UnknownProject => "session.unknown_project",
        WorkspaceError::BoundsExceeded => "session.bounds_exceeded",
        _ => OUTCOME_UNKNOWN_CODE,
    }
}

/// Stable error code of `workspace.session.{rename,kill}` per PSA-17.
fn session_action_error_code(error: WorkspaceError) -> &'static str {
    match error {
        WorkspaceError::BoundsExceeded => "session.bounds_exceeded",
        WorkspaceError::UnknownSession => "session.unknown_session",
        _ => OUTCOME_UNKNOWN_CODE,
    }
}

/// Stable error code of `workspace.tab.{rename,close}` per PSA-17.
fn tab_action_error_code(error: WorkspaceError) -> &'static str {
    match error {
        WorkspaceError::BoundsExceeded => "tab.bounds_exceeded",
        WorkspaceError::UnknownTab => "tab.unknown_tab",
        _ => TAB_OUTCOME_UNKNOWN_CODE,
    }
}

/// Stable code of a non-`Ok` platform outcome (PS-44..PS-46).
fn session_outcome_code(outcome: &PlatformOutcome<String, WorkspaceError>) -> Option<&'static str> {
    match outcome {
        PlatformOutcome::Ok(_) => None,
        PlatformOutcome::Rejected(error) => Some(session_error_code(*error)),
        PlatformOutcome::Malformed | PlatformOutcome::Transport => Some(OUTCOME_UNKNOWN_CODE),
    }
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Waker};

    use super::*;
    use tokio::sync::oneshot;

    #[test]
    fn closed_call_receiver_maps_to_outcome_unknown() {
        let (sender, receiver) = oneshot::channel::<PlatformOutcome<String, WorkspaceError>>();
        drop(sender);
        let mut pending = PendingCall::new(receiver);
        let mut task_cx = Context::from_waker(Waker::noop());
        assert!(pending.poll(&mut task_cx), "case=closed-receiver-ready");
        let outcome = pending
            .take_done()
            .expect("closed receiver yields one outcome");
        assert_eq!(
            outcome,
            PlatformOutcome::Transport,
            "case=closed-receiver-transport"
        );
        assert_eq!(
            session_outcome_code(&outcome),
            Some("session.outcome_unknown"),
            "case=closed-receiver-code"
        );
    }

    #[test]
    fn session_create_error_codes_follow_the_projects_table() {
        let cases = [
            (WorkspaceError::UnknownProject, "session.unknown_project"),
            (WorkspaceError::BoundsExceeded, "session.bounds_exceeded"),
            (WorkspaceError::UnknownSession, "session.outcome_unknown"),
            (WorkspaceError::UnknownTab, "session.outcome_unknown"),
            (WorkspaceError::UnknownPlacement, "session.outcome_unknown"),
            (WorkspaceError::UnknownInstance, "session.outcome_unknown"),
            (WorkspaceError::InstanceClosing, "session.outcome_unknown"),
            (
                WorkspaceError::IncompatibleSurface,
                "session.outcome_unknown",
            ),
            (
                WorkspaceError::DuplicateAttachment,
                "session.outcome_unknown",
            ),
            (WorkspaceError::ProjectMismatch, "session.outcome_unknown"),
        ];
        for (error, want) in cases {
            assert_eq!(session_error_code(error), want, "case={error:?}");
        }
    }

    #[test]
    fn session_and_tab_action_error_codes_follow_psa_17() {
        let session_cases = [
            (WorkspaceError::BoundsExceeded, "session.bounds_exceeded"),
            (WorkspaceError::UnknownSession, "session.unknown_session"),
            (WorkspaceError::UnknownTab, "session.outcome_unknown"),
            (WorkspaceError::UnknownProject, "session.outcome_unknown"),
            (WorkspaceError::ProjectMismatch, "session.outcome_unknown"),
        ];
        for (error, want) in session_cases {
            assert_eq!(
                session_action_error_code(error),
                want,
                "case=session:{error:?}"
            );
        }
        let tab_cases = [
            (WorkspaceError::BoundsExceeded, "tab.bounds_exceeded"),
            (WorkspaceError::UnknownTab, "tab.unknown_tab"),
            (WorkspaceError::UnknownSession, "tab.outcome_unknown"),
            (WorkspaceError::UnknownProject, "tab.outcome_unknown"),
            (WorkspaceError::ProjectMismatch, "tab.outcome_unknown"),
        ];
        for (error, want) in tab_cases {
            assert_eq!(tab_action_error_code(error), want, "case=tab:{error:?}");
        }
    }
}
