#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::process::{self, ProcRef, Size};
use lattice_app_guest::sync_state::Node;
use lattice_app_guest::{ProcEvent, Runner, export_runner_v1_1};
use lattice_echo_common::{EchoError, EchoState, SEND_METHOD, SPAWN_TEMPLATE};

/// Fixed terminal size handed to the echo process.
const ECHO_SIZE: Size = Size { cols: 80, rows: 24 };

/// The echo runner: spawns `cat`, pipes `send` payloads in, and keeps the
/// output tail as committed state.
#[derive(Default)]
struct EchoRunner {
    state: EchoState,
    echo: Option<ProcRef>,
}

impl EchoRunner {
    fn spawn_echo(&mut self) -> Result<(), EchoError> {
        if self.echo.is_none() {
            self.echo =
                Some(process::spawn(SPAWN_TEMPLATE, ECHO_SIZE).map_err(|_| EchoError::Proc)?);
        }
        Ok(())
    }
}

impl Runner for EchoRunner {
    type Error = EchoError;

    fn init(&mut self, params: &[u8]) -> Result<(), EchoError> {
        if !params.is_empty() {
            return Err(EchoError::BadRequest);
        }
        *self = Self::default();
        self.spawn_echo()
    }

    fn load(&mut self, state: &[u8]) -> Result<(), EchoError> {
        self.state = EchoState::decode(state)?;
        self.echo = None;
        Ok(())
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), EchoError> {
        if method != SEND_METHOD {
            return Err(EchoError::BadRequest);
        }
        if payload.is_empty() {
            return Ok(());
        }
        self.spawn_echo()?;
        let echo = self.echo.ok_or(EchoError::Proc)?;
        process::write(echo, payload).map_err(|_| EchoError::Proc)
    }

    fn state(&self) -> Node {
        self.state.to_node()
    }

    fn process_event(&mut self, event: &ProcEvent) -> Result<(), EchoError> {
        match event {
            ProcEvent::Output(output) => self.state.append(&output.bytes),
            ProcEvent::Exit(_) => self.state.exited = true,
            ProcEvent::Resize(_) | ProcEvent::Gap => {}
        }
        Ok(())
    }
}

export_runner_v1_1!(EchoRunner);
