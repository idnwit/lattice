//! Host side of session creation: sends `workspace.session.create` through
//! the bound worker session's typed platform RPC and reports each outcome to
//! the model (`docs/specs/ui/07-projects.md`, `docs/specs/app_sdk/14-workspace-rpc.md`).

use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::WorkerId;
use lattice_deck_session::{CallReceiver, PlatformOutcome};
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::{SessionCreateRequest, WorkspaceError};

use super::DeckHost;

/// Stable conservative code of 07-projects.md PS-45 and PS-46 for an unknown
/// transport-class session-create outcome.
pub(super) const OUTCOME_UNKNOWN_CODE: &str = "session.outcome_unknown";

/// Stable code of 07-projects.md PS-43 for a create refused on an unusable
/// worker link.
pub(super) const OFFLINE_CODE: &str = "session.offline";

/// Interim title of a session created from the project tree (PS-40).
pub(super) const SESSION_TITLE: &str = "Untitled";

/// One in-flight session create of the host, keyed by worker and project.
///
/// Host contract: at most one create per worker and project is in flight
/// because the model refuses a second submit while its pending bit is set.
pub(super) struct PendingSessionCreate {
    reply: CallReceiver<String, WorkspaceError>,
    done: Option<PlatformOutcome<String, WorkspaceError>>,
}

impl PendingSessionCreate {
    pub(super) fn new(reply: CallReceiver<String, WorkspaceError>) -> Self {
        Self { reply, done: None }
    }

    /// Polls the call receiver; a closed receiver is an unknown
    /// transport-class outcome, never proof the create did not apply.
    fn poll(&mut self, cx: &mut TaskContext<'_>) -> bool {
        if self.done.is_some() {
            return true;
        }
        match Pin::new(&mut self.reply).poll(cx) {
            Poll::Ready(Ok(outcome)) => {
                self.done = Some(outcome);
                true
            }
            Poll::Ready(Err(_closed)) => {
                self.done = Some(PlatformOutcome::Transport);
                true
            }
            Poll::Pending => false,
        }
    }

    fn take_done(&mut self) -> Option<PlatformOutcome<String, WorkspaceError>> {
        self.done.take()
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
            tracing::warn!(
                worker = %worker,
                code = OFFLINE_CODE,
                "session create refused"
            );
            self.model
                .report_session_create_error(&worker, &project, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "session create submitted");
        cx.background_executor().spawn(task).detach();
        self.session_create
            .insert((worker, project), PendingSessionCreate::new(reply));
        Delivery::Accepted
    }

    /// Polls the in-flight create receivers so the pump loop wakes on their
    /// outcomes. Returns whether any outcome is ready to consume.
    pub(super) fn poll_session_create(&mut self, task: &mut TaskContext<'_>) -> bool {
        let mut ready = false;
        for pending in self.session_create.values_mut() {
            ready |= pending.poll(task);
        }
        ready
    }

    /// Consumes every finished session-create outcome and reports it to the
    /// model, targeting only the worker and project that own each call.
    pub(super) fn finish_session_create(&mut self) -> bool {
        let ready: Vec<((WorkerId, String), PlatformOutcome<String, WorkspaceError>)> = self
            .session_create
            .iter_mut()
            .filter_map(|(key, pending)| pending.take_done().map(|outcome| (key.clone(), outcome)))
            .collect();
        let mut changed = false;
        for ((worker, project), outcome) in ready {
            self.session_create
                .remove(&(worker.clone(), project.clone()));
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
                    tracing::warn!(
                        worker = %worker,
                        code,
                        "session create outcome unknown"
                    );
                    self.model
                        .report_session_create_error(&worker, &project, code);
                }
            }
            changed = true;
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
        let keys: Vec<(WorkerId, String)> = self
            .session_create
            .keys()
            .filter(|(owner, _)| owner == worker)
            .cloned()
            .collect();
        if keys.is_empty() {
            return false;
        }
        for key in &keys {
            self.session_create.remove(key);
        }
        for (_, project) in keys {
            tracing::warn!(worker = %worker, code, "session create outcome unknown");
            self.model
                .report_session_create_error(worker, &project, code);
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
        let mut pending = PendingSessionCreate::new(receiver);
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
}
