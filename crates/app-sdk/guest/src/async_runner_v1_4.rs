//! 1.4.0 async runner WIT export implementation adding `tick`.

use std::marker::PhantomData;

use lattice_sync_state::encode_node;

use crate::abi::v1_4::runner_v1_4;
use crate::abi::v1_4::runner_v1_4::lattice::app::types;
use crate::async_runner::AsyncRunner;
use crate::cell::{put_state, state_busy, take_state};
use crate::process::{ExitStatus, ProcEvent, ProcExit, ProcOutput, ProcRef, ProcResize, Size};
use crate::task::run_export;

/// `Guest` implementation of the 1.4.0 async runner world for app type `R`.
#[doc(hidden)]
pub struct RunnerExportV1_4<R>(PhantomData<R>);

fn convert_proc_event(event: runner_v1_4::ProcEvent) -> ProcEvent {
    match event {
        runner_v1_4::ProcEvent::Output(output) => ProcEvent::Output(ProcOutput {
            proc: convert_proc_ref(output.proc),
            bytes: output.bytes,
        }),
        runner_v1_4::ProcEvent::Exit(exit) => ProcEvent::Exit(ProcExit {
            proc: convert_proc_ref(exit.proc),
            status: match exit.status {
                types::ExitStatus::Code(code) => ExitStatus::Code(code),
                types::ExitStatus::Signal(signal) => ExitStatus::Signal(signal),
            },
        }),
        runner_v1_4::ProcEvent::Resize(resize) => ProcEvent::Resize(ProcResize {
            proc: convert_proc_ref(resize.proc),
            size: Size {
                cols: resize.size.cols,
                rows: resize.size.rows,
            },
        }),
        runner_v1_4::ProcEvent::Gap => ProcEvent::Gap,
    }
}

fn convert_proc_ref(proc: types::ProcRef) -> ProcRef {
    ProcRef {
        proc: proc.proc,
        epoch: proc.epoch,
    }
}

impl<R: AsyncRunner> runner_v1_4::Guest for RunnerExportV1_4<R> {
    async fn init(params: Vec<u8>) -> Result<(), String> {
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.init(&params).await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }

    async fn load(state: Vec<u8>) -> Result<(), String> {
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.load(&state).await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }

    async fn intent(method: String, payload: Vec<u8>) -> Result<(), String> {
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.intent(&method, &payload).await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }

    async fn tick() -> Result<(), String> {
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.tick().await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }

    async fn state() -> Vec<u8> {
        if state_busy() {
            return Vec::new();
        }
        run_export(async move {
            let value = take_state::<R>()?;
            let node = value.state().await;
            put_state(value);
            Ok::<Vec<u8>, &'static str>(encode_node(&node))
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
    }

    async fn state_delta() -> Vec<u8> {
        if state_busy() {
            return Vec::new();
        }
        run_export(async move {
            let value = take_state::<R>()?;
            let delta = value.state_delta().await;
            put_state(value);
            Ok::<Vec<u8>, &'static str>(delta)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
    }

    async fn process_event(event: runner_v1_4::ProcEvent) -> Result<(), String> {
        let event = convert_proc_event(event);
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.process_event(&event).await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }

    async fn query(method: String, payload: Vec<u8>) -> Result<Vec<u8>, String> {
        run_export(async move {
            let mut value = take_state::<R>()?;
            let result = value.query(&method, &payload).await;
            put_state(value);
            result.map_err(|error| error.to_string())
        })
        .await
        .map_err(str::to_owned)?
    }
}
