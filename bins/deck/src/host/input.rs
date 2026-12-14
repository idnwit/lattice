//! Chrome and viewer input handling of the deck host: model routing and
//! host-side action dispatch.

use gpui::Context;
use lattice_deck_gpui::Delivery;
use lattice_deck_model::{AppPickerFrame, ChromeInput, DeckInputError, InputRoute, ShellInput};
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
                return Delivery::Refused;
            }
        };
        match chrome {
            ChromeInput::SubmitAddWorkerPayload { payload } => self.submit_add_worker(&payload, cx),
            ChromeInput::CopyAddWorkerDeckPayload => self.copy_deck_payload(cx),
            ChromeInput::SubmitProjectCreate(fields) => self.submit_project_create(fields, cx),
            ChromeInput::SubmitSessionCreate { worker, project } => {
                self.submit_session_create(worker, project, cx)
            }
            ChromeInput::SubmitAppPickerEntry { app } => self.submit_app_picker_entry(app, cx),
            _ => Delivery::Accepted,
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
        let Some(worker) = model.active_worker().cloned() else {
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
