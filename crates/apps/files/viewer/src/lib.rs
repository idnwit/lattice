#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::view_tree::ViewTree;
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer_v1_2};
use lattice_files_common::{FilesError, ViewerLogic};

/// The files manager viewer: SDK adapter over [`ViewerLogic`].
#[derive(Default)]
struct FilesViewer(ViewerLogic);

impl Viewer for FilesViewer {
    type Error = FilesError;

    fn load(&mut self, state: &[u8]) -> Result<(), FilesError> {
        self.0.load(state)
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        self.0.tree()
    }

    fn handle(&self, event: &InputEventRecord) -> Result<Vec<Action>, FilesError> {
        Ok(self
            .0
            .handle_record(event)
            .into_iter()
            .map(|action| Action::new(action.method(), action.payload().to_vec()))
            .collect())
    }
}

export_viewer_v1_2!(FilesViewer);
