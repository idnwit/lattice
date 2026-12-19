//! 1.3.0 async runner trait and WIT export implementation.

use std::fmt::Display;
use std::marker::PhantomData;

use lattice_sync_state::{Node, encode_node};

use crate::abi::v1_3::runner_v1_3;
use crate::abi::v1_3::runner_v1_3::lattice::app::types;
use crate::cell::{put_state, state_busy, take_state};
use crate::process::{ExitStatus, ProcEvent, ProcExit, ProcOutput, ProcRef, ProcResize, Size};
use crate::task::run_export;

/// Worker-side async app logic exported as the 1.3.0 `runner` world.
///
/// The SDK keeps exactly one value per component instance. Each export runs
/// in one task scope; tasks spawned with [`crate::spawn`] are polled
/// concurrently and cancelled and joined when the export ends (SPAWN-4).
#[allow(
    async_fn_in_trait,
    reason = "guest exports are single-threaded free functions; the generated WIT trait has the same shape"
)]
pub trait AsyncRunner: Default + 'static {
    /// App-owned error whose display text becomes the guest error string.
    type Error: Display;

    /// Initializes a new instance from create parameters (WA-17).
    ///
    /// # Errors
    ///
    /// An app error fails the initialization transaction.
    async fn init(&mut self, params: &[u8]) -> Result<(), Self::Error>;

    /// Restores committed canonical state bytes (WR-42).
    ///
    /// # Errors
    ///
    /// An app error fails the recovery transaction; the value must stay
    /// unchanged.
    async fn load(&mut self, state: &[u8]) -> Result<(), Self::Error>;

    /// Applies one intent: the final action segment and payload (WA-10).
    ///
    /// # Errors
    ///
    /// An app error must leave the state unchanged (WH-13).
    async fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), Self::Error>;

    /// The complete root state node; the SDK encodes it canonically (WR-31).
    async fn state(&self) -> Node;

    /// Optional exact state-delta bytes after `state` (WH-51).
    async fn state_delta(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Handles one typed process event (WH-55).
    ///
    /// # Errors
    ///
    /// An app error leaves committed state unchanged.
    async fn process_event(&mut self, _event: &ProcEvent) -> Result<(), Self::Error> {
        Ok(())
    }

    /// Handles one read-only app query (WH-64).
    ///
    /// # Errors
    ///
    /// An app error resets the query call without a response.
    async fn query(&mut self, _method: &str, _payload: &[u8]) -> Result<Vec<u8>, Self::Error> {
        Ok(Vec::new())
    }

    /// Handles one periodic host tick wakeup (WA-52, WR-98).
    ///
    /// # Errors
    ///
    /// An app error leaves committed state unchanged.
    #[cfg(feature = "v1_4")]
    async fn tick(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// `Guest` implementation of the 1.3.0 async runner world for app type `R`.
#[doc(hidden)]
pub struct RunnerExportV1_3<R>(PhantomData<R>);

fn convert_proc_event(event: runner_v1_3::ProcEvent) -> ProcEvent {
    match event {
        runner_v1_3::ProcEvent::Output(output) => ProcEvent::Output(ProcOutput {
            proc: convert_proc_ref(output.proc),
            bytes: output.bytes,
        }),
        runner_v1_3::ProcEvent::Exit(exit) => ProcEvent::Exit(ProcExit {
            proc: convert_proc_ref(exit.proc),
            status: match exit.status {
                types::ExitStatus::Code(code) => ExitStatus::Code(code),
                types::ExitStatus::Signal(signal) => ExitStatus::Signal(signal),
            },
        }),
        runner_v1_3::ProcEvent::Resize(resize) => ProcEvent::Resize(ProcResize {
            proc: convert_proc_ref(resize.proc),
            size: Size {
                cols: resize.size.cols,
                rows: resize.size.rows,
            },
        }),
        runner_v1_3::ProcEvent::Gap => ProcEvent::Gap,
    }
}

fn convert_proc_ref(proc: types::ProcRef) -> ProcRef {
    ProcRef {
        proc: proc.proc,
        epoch: proc.epoch,
    }
}

impl<R: AsyncRunner> runner_v1_3::Guest for RunnerExportV1_3<R> {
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

    async fn process_event(event: runner_v1_3::ProcEvent) -> Result<(), String> {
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
