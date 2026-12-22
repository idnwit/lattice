#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use lattice_app_guest::sync_state::Node;
use lattice_app_guest::{ProcError, ProcEvent, ProcRef, Runner, Size, export_runner_v1_1, process};
use lattice_terminal_common::{RunnerEffect, RunnerLogic, SHELL_TEMPLATE, TermError};

/// The terminal runner: SDK adapter over the pure runner logic.
#[derive(Default)]
struct TerminalRunner {
    logic: RunnerLogic,
    shell: Option<ProcRef>,
}

impl TerminalRunner {
    fn apply(&mut self, effects: Vec<RunnerEffect>) -> Result<(), TermError> {
        for effect in effects {
            match effect {
                RunnerEffect::Spawn { cols, rows } => {
                    let spawned = process::spawn(SHELL_TEMPLATE, Size { cols, rows })
                        .map_err(|_| TermError::NoShell)?;
                    self.shell = Some(spawned);
                    self.logic.set_shell(spawned.proc, spawned.epoch);
                }
                RunnerEffect::Write(bytes) => {
                    let shell = self.shell.ok_or(TermError::NoShell)?;
                    process::write(shell, &bytes).map_err(|_| TermError::NoShell)?;
                }
                RunnerEffect::Reply(bytes) => {
                    let shell = self.shell.ok_or(TermError::NoShell)?;
                    match process::write(shell, &bytes) {
                        // TE-28: a program that never reads loses replies only.
                        Ok(()) | Err(ProcError::InputFull) => {}
                        Err(_) => return Err(TermError::NoShell),
                    }
                }
                RunnerEffect::Resize { cols, rows } => {
                    let shell = self.shell.ok_or(TermError::NoShell)?;
                    process::resize(shell, Size { cols, rows }).map_err(|_| TermError::NoShell)?;
                }
                RunnerEffect::Finish => {
                    process::finish().map_err(|_| TermError::NoShell)?;
                    self.shell = None;
                }
            }
        }
        Ok(())
    }
}

impl Runner for TerminalRunner {
    type Error = TermError;

    fn init(&mut self, params: &[u8]) -> Result<(), TermError> {
        let effects = self.logic.init(params)?;
        self.apply(effects)
    }

    fn load(&mut self, state: &[u8]) -> Result<(), TermError> {
        self.logic.load(state)?;
        self.shell = None;
        Ok(())
    }

    fn intent(&mut self, method: &str, payload: &[u8]) -> Result<(), TermError> {
        let effects = self.logic.intent(method, payload)?;
        self.apply(effects)
    }

    fn state(&self) -> Node {
        self.logic.state()
    }

    fn state_delta(&self) -> Vec<u8> {
        self.logic.state_delta()
    }

    fn process_event(&mut self, event: &ProcEvent) -> Result<(), TermError> {
        let effects = match event {
            ProcEvent::Output(output) => {
                self.logic
                    .output(output.proc.proc, output.proc.epoch, &output.bytes)?
            }
            ProcEvent::Exit(exit) => self.logic.exit(exit.proc.proc, exit.proc.epoch),
            ProcEvent::Resize(_) | ProcEvent::Gap => Vec::new(),
        };
        self.apply(effects)
    }

    fn query(&mut self, method: &str, payload: &[u8]) -> Result<Vec<u8>, TermError> {
        self.logic.query(method, payload)
    }
}

export_runner_v1_1!(TerminalRunner);
