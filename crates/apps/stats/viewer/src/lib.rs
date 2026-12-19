#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::input_events::InputEventRecord;
use lattice_app_guest::view_tree::ViewTree;
use lattice_app_guest::{Action, RenderEnv, Viewer, export_viewer_v1_4};
use lattice_stats_common::{StatsError, ViewerLogic};

/// The worker stats viewer: `lattice:app@1.4.0` adapter over [`ViewerLogic`].
#[derive(Default)]
struct StatsViewer(ViewerLogic);

impl Viewer for StatsViewer {
    type Error = StatsError;

    fn load(&mut self, state: &[u8]) -> Result<(), StatsError> {
        self.0.load(state)
    }

    fn render(&self, _env: &RenderEnv) -> ViewTree {
        self.0.tree()
    }

    fn handle(&self, _event: &InputEventRecord) -> Result<Vec<Action>, StatsError> {
        Ok(Vec::new())
    }
}

export_viewer_v1_4!(StatsViewer);
