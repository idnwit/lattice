#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::view_tree::ViewTree;
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer_v1_1, viewer_host};
use lattice_terminal_common::{TermError, ViewerLogic};

/// The terminal viewer: SDK adapter over the pure viewer logic.
#[derive(Default)]
struct TerminalViewer(ViewerLogic);

impl Viewer for TerminalViewer {
    type Error = TermError;

    fn load(&mut self, state: &[u8]) -> Result<(), TermError> {
        self.0.load(state)
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        self.0.tree()
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, TermError> {
        Ok(self
            .0
            .handle(event)
            .into_iter()
            .map(|action| Action::new(action.method(), action.payload().to_vec()))
            .collect())
    }

    fn settings_changed(&mut self) -> Result<(), TermError> {
        let snapshot = viewer_host::settings_snapshot();
        if snapshot.is_empty() {
            return Err(TermError::BadRequest);
        }
        self.0.settings_changed();
        Ok(())
    }

    fn query_result(&mut self, _method: &str, _response: Option<&[u8]>) -> Result<(), TermError> {
        Ok(())
    }
}

export_viewer_v1_1!(TerminalViewer);
