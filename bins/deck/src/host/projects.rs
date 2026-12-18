//! Host side of project operations: `project.create`, `project.rename`, and
//! `project.remove` through the worker's typed platform RPC, reporting each
//! outcome to the model (`docs/specs/ui/07-projects.md`,
//! `docs/specs/ui/07-projects-actions.md`, `docs/specs/app_sdk/14-project-rpc.md`).

use std::task::Context as TaskContext;

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    DestructiveTarget, ProjectCreateFields, ProjectCreateFrame, RenameTarget, WorkerId,
};
use lattice_deck_session::PlatformOutcome;
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::{
    ProjectCreateRequest, ProjectError, ProjectRemoveRequest, ProjectRenameRequest,
};

use super::DeckHost;
use super::pending::{PendingCall, poll_map, take_ready, take_worker_keys};

/// Stable conservative code of 07-projects.md PS-29/PS-30 and 07-projects-actions.md
/// PSA-17 for an unknown transport-class project outcome.
pub(super) const OUTCOME_UNKNOWN_CODE: &str = "project.outcome_unknown";

/// Stable code of 07-projects.md PS-24 and 07-projects-actions.md PSA-17 for a
/// project call refused because the worker link is unusable.
pub(super) const OFFLINE_CODE: &str = "project.offline";

/// Key of one in-flight project rename or remove call.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ProjectActionKey {
    Rename(String),
    Remove(String),
}

impl ProjectActionKey {
    fn report_error(
        &self,
        host: &mut DeckHost<impl ReliableConn>,
        worker: &WorkerId,
        code: &'static str,
    ) {
        match self {
            Self::Rename(id) => {
                host.model.report_rename_error(
                    worker,
                    &RenameTarget::Project { id: id.clone() },
                    code,
                );
            }
            Self::Remove(id) => {
                host.model.report_destructive_error(
                    worker,
                    &DestructiveTarget::Project { id: id.clone() },
                    code,
                );
            }
        }
    }

    fn report_ok(&self, host: &mut DeckHost<impl ReliableConn>, worker: &WorkerId) {
        match self {
            Self::Rename(id) => {
                host.model
                    .report_rename_succeeded(worker, &RenameTarget::Project { id: id.clone() });
            }
            Self::Remove(id) => {
                host.model.report_destructive_succeeded(
                    worker,
                    &DestructiveTarget::Project { id: id.clone() },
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
            tracing::warn!(worker = %worker, code = OFFLINE_CODE, "project create refused");
            self.model
                .report_project_create_error(&worker, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "project create submitted");
        cx.background_executor().spawn(task).detach();
        self.project_create.insert(worker, PendingCall::new(reply));
        Delivery::Accepted
    }

    /// Sends one `project.rename` call for `worker` and `project` (PSA-6).
    pub(super) fn submit_project_rename(
        &mut self,
        worker: WorkerId,
        project: String,
        name: String,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let started = self.link_of(&worker).is_some_and(|link| link.usable());
        let started = if started {
            self.workers.get(&worker).and_then(|binding| {
                let session = binding.session.as_ref()?;
                Some(session.start_project_rename(ProjectRenameRequest {
                    project: project.clone(),
                    name,
                }))
            })
        } else {
            None
        };
        let key = ProjectActionKey::Rename(project);
        let Some((reply, task)) = started else {
            tracing::warn!(worker = %worker, code = OFFLINE_CODE, "project rename refused");
            key.report_error(self, &worker, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "project rename submitted");
        cx.background_executor().spawn(task).detach();
        self.project_actions
            .insert((worker, key), PendingCall::new(reply));
        Delivery::Accepted
    }

    /// Sends one `project.remove` call for `worker` and `project` (PSA-13).
    pub(super) fn submit_project_remove(
        &mut self,
        worker: WorkerId,
        project: String,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let started = self.link_of(&worker).is_some_and(|link| link.usable());
        let started = if started {
            self.workers.get(&worker).and_then(|binding| {
                let session = binding.session.as_ref()?;
                Some(session.start_project_remove(ProjectRemoveRequest {
                    project: project.clone(),
                }))
            })
        } else {
            None
        };
        let key = ProjectActionKey::Remove(project);
        let Some((reply, task)) = started else {
            tracing::warn!(worker = %worker, code = OFFLINE_CODE, "project remove refused");
            key.report_error(self, &worker, OFFLINE_CODE);
            return Delivery::Refused;
        };
        tracing::info!(worker = %worker, "project remove submitted");
        cx.background_executor().spawn(task).detach();
        self.project_actions
            .insert((worker, key), PendingCall::new(reply));
        Delivery::Accepted
    }

    /// Polls the in-flight create receiver so the pump loop wakes on its
    /// outcome. Returns whether the outcome is ready to consume.
    pub(super) fn poll_project_create(&mut self, task: &mut TaskContext<'_>) -> bool {
        poll_map(&mut self.project_create, task)
    }

    /// Polls in-flight project rename and remove receivers.
    pub(super) fn poll_project_actions(&mut self, task: &mut TaskContext<'_>) -> bool {
        poll_map(&mut self.project_actions, task)
    }

    /// Consumes every finished create outcome and reports it to the model,
    /// targeting only the worker that owns each call.
    pub(super) fn finish_project_create(&mut self) -> bool {
        let ready = take_ready(&mut self.project_create);
        let changed = !ready.is_empty();
        for (worker, outcome) in ready {
            match outcome {
                PlatformOutcome::Ok(_) => {
                    tracing::info!(worker = %worker, "project create confirmed");
                    self.model.report_project_create_succeeded(&worker);
                }
                PlatformOutcome::Rejected(error) => {
                    let code = project_error_code(error);
                    tracing::warn!(worker = %worker, code, "project create rejected");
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
        }
        changed
    }

    /// Consumes every finished project rename or remove outcome and reports it
    /// to the model.
    pub(super) fn finish_project_actions(&mut self) -> bool {
        let ready = take_ready(&mut self.project_actions);
        let changed = !ready.is_empty();
        for ((worker, key), outcome) in ready {
            match outcome {
                PlatformOutcome::Ok(()) => {
                    tracing::info!(worker = %worker, "project action confirmed");
                    key.report_ok(self, &worker);
                }
                PlatformOutcome::Rejected(error) => {
                    let code = project_action_error_code(error);
                    tracing::warn!(worker = %worker, code, "project action rejected");
                    key.report_error(self, &worker, code);
                }
                PlatformOutcome::Malformed | PlatformOutcome::Transport => {
                    tracing::warn!(
                        worker = %worker,
                        code = OUTCOME_UNKNOWN_CODE,
                        "project action outcome unknown"
                    );
                    key.report_error(self, &worker, OUTCOME_UNKNOWN_CODE);
                }
            }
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
        tracing::warn!(worker = %worker, code, "project create outcome unknown");
        self.model.report_project_create_error(worker, code);
        true
    }

    /// Fails every in-flight project rename/remove of `worker` conservatively.
    pub(super) fn fail_project_actions_for(
        &mut self,
        worker: &WorkerId,
        code: &'static str,
    ) -> bool {
        let keys = take_worker_keys(&mut self.project_actions, worker);
        if keys.is_empty() {
            return false;
        }
        for key in keys {
            tracing::warn!(worker = %worker, code, "project action outcome unknown");
            key.report_error(self, worker, code);
        }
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
        ProjectError::UnknownProject => "project.unknown_project",
        ProjectError::HasSessions => "project.has_sessions",
    }
}

/// Stable error code of `project.rename` / `project.remove` per PSA-17.
fn project_action_error_code(error: ProjectError) -> &'static str {
    match error {
        ProjectError::BoundsExceeded
        | ProjectError::DuplicateName
        | ProjectError::UnknownProject
        | ProjectError::HasSessions => project_error_code(error),
        ProjectError::InvalidFolder | ProjectError::FolderDenied => OUTCOME_UNKNOWN_CODE,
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
            (ProjectError::UnknownProject, "project.unknown_project"),
            (ProjectError::HasSessions, "project.has_sessions"),
        ];
        for (error, want) in cases {
            assert_eq!(project_error_code(error), want, "case={error:?}");
        }
    }

    #[test]
    fn project_action_error_codes_follow_psa_17() {
        let cases = [
            (ProjectError::InvalidFolder, "project.outcome_unknown"),
            (ProjectError::FolderDenied, "project.outcome_unknown"),
            (ProjectError::BoundsExceeded, "project.bounds_exceeded"),
            (ProjectError::DuplicateName, "project.duplicate_name"),
            (ProjectError::UnknownProject, "project.unknown_project"),
            (ProjectError::HasSessions, "project.has_sessions"),
        ];
        for (error, want) in cases {
            assert_eq!(project_action_error_code(error), want, "case={error:?}");
        }
    }
}
