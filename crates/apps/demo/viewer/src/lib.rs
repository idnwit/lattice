#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::view_tree::ViewTree;
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer};
use lattice_demo_common::{DemoError, ViewerLogic};

/// The demo viewer: SDK adapter over the pure [`ViewerLogic`].
#[derive(Default)]
struct DemoViewer(ViewerLogic);

impl Viewer for DemoViewer {
    type Error = DemoError;

    fn load(&mut self, state: &[u8]) -> Result<(), DemoError> {
        self.0.load(state)
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        self.0.tree()
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, DemoError> {
        Ok(self
            .0
            .handle_record(event)
            .into_iter()
            .map(|action| Action::new(action.method(), action.payload().to_vec()))
            .collect())
    }
}

export_viewer!(DemoViewer);
