#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::sync_state::Node;
use lattice_app_guest::{Runner, export_runner};
use lattice_demo_common::{DemoError, RunnerLogic};

/// The demo runner: SDK adapter over the pure [`RunnerLogic`].
#[derive(Default)]
struct DemoRunner(RunnerLogic);

impl Runner for DemoRunner {
    type Error = DemoError;

    fn init(&mut self, params: &[u8]) -> Result<(), DemoError> {
        self.0.init(params)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), DemoError> {
        self.0.load(state)
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), DemoError> {
        self.0.intent(method, payload)
    }

    fn state(&self) -> Node {
        self.0.state().to_node()
    }
}

export_runner!(DemoRunner);
