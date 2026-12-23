//! Chrome and viewer input handling of the deck host: model routing and
//! host-side action dispatch.

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{
    AppPickerFrame, ChromeInput, DeckInputError, DestructiveConfirmFrame, DestructiveTarget,
    InputRoute, RenameFrame, RenameTarget, ShellInput,
};
use lattice_reliable_contract::ReliableConn;

use super::DeckHost;
use super::sessions;

impl<C> DeckHost<C>
where
    C: ReliableConn + Clone + Sync + 'static,
    C::Send: 'static,
{
    pub(super) fn chrome_input(&mut self, chrome: ChromeInput, cx: &mut Context<Self>) -> Delivery {
        let session_worker = match &chrome {
            ChromeInput::SubmitSessionCreate { worker, .. } => Some(worker.clone()),
            _ => None,
        };
        let picker_submit = matches!(&chrome, ChromeInput::SubmitAppPickerEntry { .. });
        let rename_submit = matches!(&chrome, ChromeInput::SubmitRename { .. });
        let destructive_submit = matches!(&chrome, ChromeInput::SubmitDestructiveConfirm);
        let chrome = match self.model.route_input(ShellInput::Chrome(chrome)) {
            Ok(InputRoute::Chrome(chrome)) => chrome,
            Ok(InputRoute::Viewer { .. }) => return Delivery::Refused,
            Err(error) => {
                if matches!(error, DeckInputError::LinkUnusable)
                    && let Some(worker) = session_worker
                {
                    tracing::warn!(
                        worker = %worker,
                        code = sessions::OFFLINE_CODE,
                        "session create refused"
                    );
                }
                if picker_submit && !matches!(error, DeckInputError::Busy) {
                    self.log_app_picker_refusal();
                }
                if rename_submit && matches!(error, DeckInputError::LinkUnusable) {
                    self.log_rename_refusal();
                }
                if destructive_submit && matches!(error, DeckInputError::LinkUnusable) {
                    self.log_destructive_refusal();
                }
                return Delivery::Refused;
            }
        };
        match chrome {
            ChromeInput::SubmitAddWorkerPayload { payload } => {
                self.submit_add_worker(&payload, cx);
                Delivery::Accepted
            }
            ChromeInput::CloseAddWorker => {
                self.cancel_add(cx);
                Delivery::Accepted
            }
            ChromeInput::SubmitProjectCreate(fields) => self.submit_project_create(fields, cx),
            ChromeInput::SubmitSessionCreate { worker, project } => {
                self.submit_session_create(worker, project, cx)
            }
            ChromeInput::SubmitAppPickerEntry { app } => self.submit_app_picker_entry(app, cx),
            ChromeInput::SubmitRename { name } => self.submit_rename(name, cx),
            ChromeInput::SubmitDestructiveConfirm => self.submit_destructive_confirm(cx),
            _ => Delivery::Accepted,
        }
    }

    fn submit_rename(&mut self, name: String, cx: &mut Context<Self>) -> Delivery {
        let RenameFrame::Dialog(dialog) = self.model.shell_frame().rename().clone() else {
            return Delivery::Refused;
        };
        let worker = dialog.worker().clone();
        match dialog.target().clone() {
            RenameTarget::Project { id } => self.submit_project_rename(worker, id, name, cx),
            target @ (RenameTarget::Session { .. } | RenameTarget::Tab { .. }) => {
                self.submit_workspace_rename(worker, target, name, cx)
            }
        }
    }

    fn submit_destructive_confirm(&mut self, cx: &mut Context<Self>) -> Delivery {
        let DestructiveConfirmFrame::Dialog(dialog) =
            self.model.shell_frame().destructive_confirm().clone()
        else {
            return Delivery::Refused;
        };
        let worker = dialog.worker().clone();
        match dialog.target().clone() {
            DestructiveTarget::Project { id } => self.submit_project_remove(worker, id, cx),
            target @ (DestructiveTarget::Session { .. }
            | DestructiveTarget::Tab { .. }
            | DestructiveTarget::TabKill { .. }) => {
                self.submit_workspace_destructive(worker, target, cx)
            }
        }
    }

    fn log_rename_refusal(&self) {
        if let RenameFrame::Dialog(dialog) = self.model.shell_frame().rename()
            && let Some(code) = dialog.error()
        {
            tracing::warn!(worker = %dialog.worker(), code, "rename refused");
        }
    }

    fn log_destructive_refusal(&self) {
        if let DestructiveConfirmFrame::Dialog(dialog) =
            self.model.shell_frame().destructive_confirm()
            && let Some(code) = dialog.error()
        {
            tracing::warn!(
                worker = %dialog.worker(),
                code,
                "destructive action refused"
            );
        }
    }

    fn log_app_picker_refusal(&self) {
        if let AppPickerFrame::Open(dialog) = self.model.shell_frame().app_picker()
            && let Some(code) = dialog.error()
        {
            tracing::warn!(
                worker = %dialog.worker(),
                code,
                "app picker refused"
            );
        }
    }

    pub(super) fn viewer_input(&mut self, input: ShellInput) -> Delivery {
        let Self { model, workers, .. } = self;
        let named = match &input {
            ShellInput::Viewer(viewer) => viewer.worker(),
            ShellInput::Chrome(_) => None,
        };
        let Some(worker) = named.or_else(|| model.active_worker()).cloned() else {
            return Delivery::Refused;
        };
        let Some(binding) = workers.get_mut(&worker) else {
            return Delivery::Refused;
        };
        let Some(session) = binding.session.as_mut() else {
            return Delivery::Refused;
        };
        match session.input(model, input) {
            Ok(_) => Delivery::Accepted,
            Err(_) => Delivery::Refused,
        }
    }
}
