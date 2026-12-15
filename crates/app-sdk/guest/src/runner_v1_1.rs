use std::marker::PhantomData;

use lattice_sync_state::encode_node;

use crate::abi::v1_1::runner_v1_1;
use crate::cell::with_state;
use crate::runner::Runner;

/// `Guest` implementation of the 1.1.0 runner world for app type `R`.
#[doc(hidden)]
pub struct RunnerExportV1_1<R>(PhantomData<R>);

impl<R: Runner> runner_v1_1::Guest for RunnerExportV1_1<R> {
    fn init(params: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| runner.init(&params).map_err(|error| error.to_string()))?
    }

    fn load(bytes: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| runner.load(&bytes).map_err(|error| error.to_string()))?
    }

    fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        with_state(|runner: &mut R| {
            runner
                .intent(&method, &payload)
                .map_err(|error| error.to_string())
        })?
    }

    fn state() -> Vec<u8> {
        with_state(|runner: &mut R| encode_node(&runner.state())).unwrap_or_default()
    }

    fn state_delta() -> Vec<u8> {
        with_state(|runner: &mut R| runner.state_delta()).unwrap_or_default()
    }

    fn process_event(event: runner_v1_1::ProcEvent) -> Result<(), String> {
        with_state(|runner: &mut R| {
            runner
                .process_event(&event)
                .map_err(|error| error.to_string())
        })?
    }

    fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        with_state(|runner: &mut R| {
            runner
                .query(&method, &payload)
                .map_err(|error| error.to_string())
        })?
    }
}
