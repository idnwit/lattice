//! Host side of project creation: sends `project.create` through the active
//! worker's typed platform RPC and reports each outcome to the model
//! (`docs/specs/ui/07-projects.md`, `docs/specs/app_sdk/14-project-rpc.md`).

use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{ProjectCreateFields, ProjectCreateFrame, WorkerId};
use lattice_deck_session::{CallReceiver, PlatformOutcome};
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::{ProjectCreateRequest, ProjectError};

use super::DeckHost;

/// Stable conservative code of 07-projects.md PS-29 and PS-30 for an unknown
/// transport-class create outcome.
pub(super) const OUTCOME_UNKNOWN_CODE: &str = "project.outcome_unknown";

/// Stable code of 07-projects.md PS-24 for a create refused because the
/// worker link is unusable.
pub(super) const OFFLINE_CODE: &str = "project.offline";

/// One in-flight project create of the host.
///
/// Host contract: at most one create per worker is in flight because the
/// model refuses a second submit for a worker while its pending bit is set.
pub(super) struct PendingProjectCreate {
    reply: CallReceiver<String, ProjectError>,
    done: Option<PlatformOutcome<String, ProjectError>>,
}

impl PendingProjectCreate {
    pub(super) fn new(reply: CallReceiver<String, ProjectError>) -> Self {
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

    fn take_done(&mut self) -> Option<PlatformOutcome<String, ProjectError>> {
        self.done.take()
    }
}

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Sends one validated dialog submission to the worker named by the open
    /// dialog, or refuses it with `project.offline` when the link is unusable.
    pub(super) fn submit_project_create(
        &mut self,
        fields: ProjectCreateFields,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let ProjectCreateFrame::Dialog(dialog) = self.model.shell_frame().project_create().clone()
        else {
            return Delivery::Refused;
        };
        let worker = dialog.worker().clone();
        let started = self.link_of(&worker).is_some_and(|link| link.usable());
        let started = if started {
            self.workers.get_mut(&worker).and_then(|binding| {
                let session = binding.session.as_ref()?;
                let request = ProjectCreateRequest {
                    name: fields.name().to_owned(),
                    folder: fields.folder().to_owned(),
                };
                Some(session.start_project_create(request))
            })
        } else {
            None
        };
        let Some((reply, task)) = started else {
            tracing::warn!(
                worker = %worker,
                code = OFFLINE_CODE,
                "project create refused"
            );
            self.model
                .report_project_create_error(&worker, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "project create submitted");
        cx.background_executor().spawn(task).detach();
        self.project_create
            .insert(worker, PendingProjectCreate::new(reply));
        Delivery::Accepted
    }

    /// Polls the in-flight create receiver so the pump loop wakes on its
    /// outcome. Returns whether the outcome is ready to consume.
    pub(super) fn poll_project_create(&mut self, task: &mut TaskContext<'_>) -> bool {
        let mut ready = false;
        for pending in self.project_create.values_mut() {
            ready |= pending.poll(task);
        }
        ready
    }

    /// Consumes every finished create outcome and reports it to the model,
    /// targeting only the worker that owns each call.
    pub(super) fn finish_project_create(&mut self) -> bool {
        let ready: Vec<(WorkerId, PlatformOutcome<String, ProjectError>)> = self
            .project_create
            .iter_mut()
            .filter_map(|(worker, pending)| {
                pending.take_done().map(|outcome| (worker.clone(), outcome))
            })
            .collect();
        let mut changed = false;
        for (worker, outcome) in ready {
            self.project_create.remove(&worker);
            match outcome {
                PlatformOutcome::Ok(_) => {
                    tracing::info!(worker = %worker, "project create confirmed");
                    self.model.report_project_create_succeeded(&worker);
                }
                PlatformOutcome::Rejected(error) => {
                    let code = project_error_code(error);
                    tracing::warn!(
                        worker = %worker,
                        code,
                        "project create rejected"
                    );
                    self.model.report_project_create_error(&worker, code);
                }
                PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                    tracing::warn!(
                        worker = %worker,
                        code = OUTCOME_UNKNOWN_CODE,
                        "project create outcome unknown"
                    );
                    self.model
                        .report_project_create_error(&worker, OUTCOME_UNKNOWN_CODE);
                }
            }
            changed = true;
        }
        changed
    }

    /// Fails an in-flight create of `worker` conservatively, dropping its
    /// receiver so the outcome can never arrive or stick as pending.
    pub(super) fn fail_project_create_for(
        &mut self,
        worker: &WorkerId,
        code: &'static str,
    ) -> bool {
        if self.project_create.remove(worker).is_none() {
            return false;
        }
        tracing::warn!(
            worker = %worker,
            code,
            "project create outcome unknown"
        );
        self.model.report_project_create_error(worker, code);
        true
    }
}

/// Stable error code of one typed `project.create` rejection (PJR-8).
fn project_error_code(error: ProjectError) -> &'static str {
    match error {
        ProjectError::InvalidFolder => "project.invalid_folder",
        ProjectError::FolderDenied => "project.folder_denied",
        ProjectError::BoundsExceeded => "project.bounds_exceeded",
        ProjectError::DuplicateName => "project.duplicate_name",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_project_error_maps_to_its_stable_code() {
        let cases = [
            (ProjectError::InvalidFolder, "project.invalid_folder"),
            (ProjectError::FolderDenied, "project.folder_denied"),
            (ProjectError::BoundsExceeded, "project.bounds_exceeded"),
            (ProjectError::DuplicateName, "project.duplicate_name"),
        ];
        for (error, want) in cases {
            assert_eq!(project_error_code(error), want, "case={error:?}");
        }
    }
}
