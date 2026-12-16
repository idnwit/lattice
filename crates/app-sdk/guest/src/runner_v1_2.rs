use std::marker::PhantomData;

use lattice_sync_state::encode_node;

use crate::abi::v1_2::runner_v1_2;
use crate::cell::with_state;
use crate::runner::Runner;

/// `Guest` implementation of the 1.2.0 runner world for app type `R`.
#[doc(hidden)]
pub struct RunnerExportV1_2<R>(PhantomData<R>);

fn convert_proc_event(event: runner_v1_2::lattice::app::types::ProcEvent) -> crate::ProcEvent {
    use crate::abi::v1_2::runner_v1_2::lattice::app::types as wit;
    match event {
        wit::ProcEvent::Output(output) => crate::ProcEvent::Output(crate::ProcOutput {
            proc: convert_proc_ref(output.proc),
            bytes: output.bytes,
        }),
        wit::ProcEvent::Exit(exit) => crate::ProcEvent::Exit(crate::ProcExit {
            proc: convert_proc_ref(exit.proc),
            status: convert_exit_status(exit.status),
        }),
        wit::ProcEvent::Resize(resize) => crate::ProcEvent::Resize(crate::ProcResize {
            proc: convert_proc_ref(resize.proc),
            size: crate::Size {
                cols: resize.size.cols,
                rows: resize.size.rows,
            },
        }),
        wit::ProcEvent::Gap => crate::ProcEvent::Gap,
    }
}

fn convert_proc_ref(proc: runner_v1_2::lattice::app::types::ProcRef) -> crate::ProcRef {
    crate::ProcRef {
        proc: proc.proc,
        epoch: proc.epoch,
    }
}

fn convert_exit_status(status: runner_v1_2::lattice::app::types::ExitStatus) -> crate::ExitStatus {
    match status {
        runner_v1_2::lattice::app::types::ExitStatus::Code(code) => crate::ExitStatus::Code(code),
        runner_v1_2::lattice::app::types::ExitStatus::Signal(signal) => {
            crate::ExitStatus::Signal(signal)
        }
    }
}

impl<R: Runner> runner_v1_2::Guest for RunnerExportV1_2<R> {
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

    fn process_event(event: runner_v1_2::ProcEvent) -> Result<(), String> {
        let event = convert_proc_event(event);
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
