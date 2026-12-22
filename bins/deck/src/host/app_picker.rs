//! Host side of the app picker: starts creation sequences through the
//! session sequencer and reports their outcomes to the model
//! (`docs/specs/ui/08-app-picker.md`).

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{AppPickerEntry, AppPickerFrame, AppPickerTarget, WorkerId};
use lattice_deck_session::{CreateError, CreateId, CreateRequest, CreateStartError, CreateTarget};
use lattice_reliable_contract::ReliableConn;
use lattice_workspace::{InstanceError, WorkspaceError};

use super::{DeckHost, tab_names};

/// Host-supplied picker entries (AP-1..AP-3).
///
/// The shipping deck offers the built-in terminal app. The local Docker
/// test setup build enables `test-apps`, which also offers the test-only
/// sample package.
pub(super) fn picker_entries() -> Vec<AppPickerEntry> {
    let mut entries = vec![AppPickerEntry::new(
        lattice_terminal_package::APP_ID,
        "Terminal",
    )];
    #[cfg(feature = "test-apps")]
    entries.push(AppPickerEntry::new(
        lattice_sample_package::APP_ID,
        "Sample",
    ));
    entries
}

/// Stable code of AP-26 for a submission refused on an unusable worker link.
pub(super) const OFFLINE_CODE: &str = "app.offline";
/// Stable conservative code of AP-29 for an unknown transport-class outcome.
pub(super) const OUTCOME_UNKNOWN_CODE: &str = "app.outcome_unknown";
/// Stable code when the sequencer refuses a start at `MAX_ACTIVE_CREATES`.
pub(super) const CREATE_BUSY_CODE: &str = "app.create_busy";
/// Stable code for a request that fails local id or encoding validation.
pub(super) const INVALID_REQUEST_CODE: &str = "app.invalid_request";
/// Stable code when a new-tab target session is absent.
const NO_SESSION_CODE: &str = "app.no_session";
/// Stable code when an existing-tab target tab is absent.
const NO_TAB_CODE: &str = "app.no_tab";

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    /// Starts one picker creation sequence for the open dialog's target and
    /// entry. The model already gated the entry and pending state.
    pub(super) fn submit_app_picker_entry(
        &mut self,
        app: String,
        cx: &mut Context<Self>,
    ) -> Delivery {
        let AppPickerFrame::Open(dialog) = self.model.shell_frame().app_picker().clone() else {
            return Delivery::Refused;
        };
        let worker = dialog.worker().clone();
        let target = dialog.target().clone();
        let usable = self.link_of(&worker).is_some_and(|link| link.usable());
        if !usable
            || !self
                .workers
                .get(&worker)
                .is_some_and(|binding| binding.session.is_some())
        {
            self.refuse_picker(&worker, OFFLINE_CODE);
            return Delivery::Refused;
        }
        let Some(project) = self
            .model
            .target_project(&worker, &target)
            .map(str::to_owned)
        else {
            self.refuse_picker(&worker, missing_target_code(&target));
            return Delivery::Refused;
        };
        let Some(create_target) = build_target(&target, || self.new_tab_title(&target)) else {
            self.refuse_picker(&worker, missing_target_code(&target));
            return Delivery::Refused;
        };
        let Some(request) = CreateRequest::new(app, project, create_target) else {
            self.refuse_picker(&worker, INVALID_REQUEST_CODE);
            return Delivery::Refused;
        };
        let started = self.workers.get_mut(&worker).and_then(|binding| {
            let session = binding.session.as_mut()?;
            Some(session.create_instance(request))
        });
        match started {
            Some(Ok(id)) => {
                self.app_picker_create.insert(worker.clone(), id);
                self.model.report_app_picker_succeeded(&worker);
                tracing::info!(worker = %worker, "app picker create submitted");
                self.spawn_tasks(cx);
                Delivery::Accepted
            }
            Some(Err(CreateStartError::Busy)) => {
                self.refuse_picker(&worker, CREATE_BUSY_CODE);
                Delivery::Refused
            }
            None => {
                self.refuse_picker(&worker, OFFLINE_CODE);
                Delivery::Refused
            }
        }
    }

    /// A random title unused by the tabs of the target session (AP-34, AP-35).
    fn new_tab_title(&self, target: &AppPickerTarget) -> String {
        let frame = self.model.shell_frame();
        let sessions = frame.workspace().sessions().iter();
        let taken: Vec<&str> = sessions
            .filter(|session| Some(session.id()) == target.session())
            .flat_map(|session| session.tabs())
            .map(|tab| tab.title())
            .collect();
        // Without entropy the title is only less varied, never missing.
        tab_names::pick(getrandom::u64().unwrap_or_default(), &taken)
    }

    fn refuse_picker(&mut self, worker: &WorkerId, code: &'static str) {
        tracing::warn!(worker = %worker, code, "app picker refused");
        self.model.report_app_picker_error(worker, code);
    }

    /// Polls every tracked creation sequence's inspection state and reports
    /// terminal outcomes to the model. Terminal entries are forgotten before
    /// the bounded terminal table can fill.
    pub(super) fn finish_app_picker_create(&mut self) -> bool {
        let tracked: Vec<(WorkerId, CreateId)> = self
            .app_picker_create
            .iter()
            .map(|(worker, id)| (worker.clone(), *id))
            .collect();
        let mut changed = false;
        for (worker, id) in tracked {
            let state = self
                .workers
                .get(&worker)
                .and_then(|binding| binding.session.as_ref())
                .and_then(|session| session.create_state(id));
            let Some(state) = state else {
                self.app_picker_create.remove(&worker);
                self.refuse_picker(&worker, OUTCOME_UNKNOWN_CODE);
                changed = true;
                continue;
            };
            match state.phase() {
                lattice_deck_session::CreatePhase::Created => {
                    let tab = state.tab().map(str::to_owned);
                    self.forget_picker_create(&worker, id);
                    self.app_picker_create.remove(&worker);
                    self.model
                        .report_app_picker_created(&worker, tab.as_deref());
                    tracing::info!(worker = %worker, "app picker created");
                    changed = true;
                }
                lattice_deck_session::CreatePhase::Failed => {
                    let code = state
                        .failure()
                        .map(|failure| create_error_code(failure.error()))
                        .unwrap_or(OUTCOME_UNKNOWN_CODE);
                    self.forget_picker_create(&worker, id);
                    self.app_picker_create.remove(&worker);
                    tracing::warn!(worker = %worker, code, "app picker create failed");
                    self.model.report_app_picker_error(&worker, code);
                    changed = true;
                }
                _ => {}
            }
        }
        changed
    }

    fn forget_picker_create(&mut self, worker: &WorkerId, id: CreateId) {
        if let Some(binding) = self.workers.get_mut(worker)
            && let Some(session) = binding.session.as_mut()
        {
            let _forgotten = session.forget_create(id);
        }
    }

    /// Fails `worker`'s active picker creation on rebind, connection close, or
    /// core link loss: the sequence becomes terminal, is forgotten, and the
    /// visible picker shows `app.outcome_unknown` unless a compensating typed
    /// attachment failure keeps its typed code (AP-11, AP-29).
    pub(super) fn fail_app_picker_create_for(
        &mut self,
        worker: &WorkerId,
        code: &'static str,
    ) -> bool {
        let tracked = self.app_picker_create.remove(worker);
        let mut code = code;
        if let Some(id) = tracked
            && let Some(binding) = self.workers.get_mut(worker)
            && let Some(session) = binding.session.as_mut()
        {
            let _failed = session.fail_create_unknown(id);
            if let Some(failure) = session.create_state(id).and_then(|state| state.failure()) {
                code = create_error_code(failure.error());
            }
            let _forgotten = session.forget_create(id);
        }
        let pending = self.model.app_picker_pending(worker);
        if pending || tracked.is_some() {
            if code == OUTCOME_UNKNOWN_CODE {
                tracing::warn!(worker = %worker, code, "app picker create outcome unknown");
            } else {
                tracing::warn!(worker = %worker, code, "app picker create failed");
            }
            self.model.report_app_picker_error(worker, code);
            true
        } else {
            false
        }
    }
}

fn build_target(target: &AppPickerTarget, title: impl FnOnce() -> String) -> Option<CreateTarget> {
    match (target.session(), target.tab()) {
        (Some(session), None) => CreateTarget::new_tab(session, title()),
        (None, Some(tab)) => CreateTarget::existing_tab(tab),
        _ => None,
    }
}

fn missing_target_code(target: &AppPickerTarget) -> &'static str {
    if target.tab().is_some() {
        NO_TAB_CODE
    } else {
        NO_SESSION_CODE
    }
}

/// Stable code table of `docs/specs/ui/08-app-picker.md` for one typed
/// creation failure (AP-9).
pub(super) fn create_error_code(error: CreateError) -> &'static str {
    match error {
        CreateError::Instance(error) => match error {
            InstanceError::UnknownApp => "app.unknown_app",
            InstanceError::UnknownInstance => "app.unknown_instance",
            InstanceError::NotPaneMode => "app.not_pane_mode",
            InstanceError::LimitReached => "app.limit_reached",
            InstanceError::UnknownProject => "app.unknown_project",
        },
        CreateError::Workspace(error) => match error {
            WorkspaceError::UnknownSession => "app.unknown_session",
            WorkspaceError::UnknownTab => "app.unknown_tab",
            WorkspaceError::UnknownPlacement => "app.unknown_placement",
            WorkspaceError::UnknownInstance => "app.unknown_instance",
            WorkspaceError::InstanceClosing => "app.instance_closing",
            WorkspaceError::IncompatibleSurface => "app.incompatible_surface",
            WorkspaceError::DuplicateAttachment => "app.duplicate_attachment",
            WorkspaceError::BoundsExceeded => "app.bounds_exceeded",
            WorkspaceError::UnknownProject => "app.unknown_project",
            WorkspaceError::ProjectMismatch => "app.project_mismatch",
        },
        CreateError::Unknown => OUTCOME_UNKNOWN_CODE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creation_error_codes_follow_the_picker_table() {
        let cases = [
            (
                CreateError::Instance(InstanceError::UnknownApp),
                "app.unknown_app",
            ),
            (
                CreateError::Instance(InstanceError::NotPaneMode),
                "app.not_pane_mode",
            ),
            (
                CreateError::Instance(InstanceError::LimitReached),
                "app.limit_reached",
            ),
            (
                CreateError::Instance(InstanceError::UnknownProject),
                "app.unknown_project",
            ),
            (
                CreateError::Workspace(WorkspaceError::UnknownSession),
                "app.unknown_session",
            ),
            (
                CreateError::Workspace(WorkspaceError::UnknownTab),
                "app.unknown_tab",
            ),
            (
                CreateError::Workspace(WorkspaceError::DuplicateAttachment),
                "app.duplicate_attachment",
            ),
            (
                CreateError::Workspace(WorkspaceError::BoundsExceeded),
                "app.bounds_exceeded",
            ),
            (
                CreateError::Workspace(WorkspaceError::ProjectMismatch),
                "app.project_mismatch",
            ),
            (CreateError::Unknown, "app.outcome_unknown"),
        ];
        assert_eq!(CREATE_BUSY_CODE, "app.create_busy");
        for (error, want) in cases {
            assert_eq!(create_error_code(error), want, "case={error:?}");
        }
    }
}
