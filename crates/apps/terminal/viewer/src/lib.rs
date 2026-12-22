#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::view_tree::ViewTree;
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer_v1_1, viewer_host};
use lattice_terminal_common::{Outputs, TermError, ViewerLogic};

/// The terminal viewer: SDK adapter over the pure viewer logic.
#[derive(Default)]
struct TerminalViewer(ViewerLogic);

impl Viewer for TerminalViewer {
    type Error = TermError;

    fn load(&mut self, state: &[u8]) -> Result<(), TermError> {
        let outputs = self.0.load(state)?;
        self.perform(outputs);
        Ok(())
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        self.0.tree()
    }

    fn handle_mut(&mut self, event: &InputEventRecord) -> Result<Vec<Action>, TermError> {
        let outputs = self.0.handle(event);
        let actions = outputs
            .actions
            .iter()
            .map(|action| Action::new(action.method(), action.payload().to_vec()))
            .collect();
        self.perform(outputs);
        Ok(actions)
    }

    fn settings_changed(&mut self) -> Result<(), TermError> {
        let snapshot = viewer_host::settings_snapshot();
        if snapshot.is_empty() {
            return Err(TermError::BadRequest);
        }
        self.0.settings_changed();
        Ok(())
    }

    fn query_result(&mut self, method: &str, response: Option<&[u8]>) -> Result<(), TermError> {
        let outputs = self.0.query_result(method, response);
        self.perform(outputs);
        Ok(())
    }
}

impl TerminalViewer {
    /// Runs the host calls the pure logic asked for.
    fn perform(&mut self, outputs: Outputs) {
        if let Some(text) = outputs.clipboard {
            // A refused write changes nothing here; the deck owns its notice.
            let _refused = viewer_host::write_clipboard(&text);
        }
        notify(outputs.notice);
        if let Some(query) = outputs.query
            && viewer_host::query(query.method(), query.payload()).is_err()
        {
            notify(self.0.query_refused().notice);
        }
    }
}

fn notify(notice: Option<(&str, &str)>) {
    if let Some((title, body)) = notice {
        // A refused notice changes nothing here; the copy stays refused.
        let _refused = viewer_host::notify(title, body);
    }
}

export_viewer_v1_1!(TerminalViewer);
