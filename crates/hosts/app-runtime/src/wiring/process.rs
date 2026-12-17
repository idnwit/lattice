//! Process host construction shared by legacy and 1.3 runner wiring.

use std::path::PathBuf;

use lattice_app_host::{ProcessRecord, ProcessRecovery, RunnerContext};
use lattice_proc_host::{
    DaemonProcessHost, ExitSnapshot as HostExit, ProcHostConfig, ProcessSnapshot, ReplayTable,
    SpawnTemplate as HostSpawnTemplate,
};
use lattice_wasm_engine::{ProcessHost, UnavailableProcessHost, WasmEngineError};
use lattice_wasm_runtime::{ExitStatus, ProcessError};

/// Process daemon wiring attached by the worker runtime at startup.
#[derive(Clone, Debug)]
pub(crate) struct DaemonWiring {
    pub(crate) socket: PathBuf,
    pub(crate) shell: String,
}

fn replay_table(recovery: &ProcessRecovery) -> Result<ReplayTable, WasmEngineError> {
    let mut records = Vec::with_capacity(recovery.processes().len());
    for record in recovery.processes() {
        records.push(process_snapshot(record)?);
    }
    ReplayTable::new(
        records,
        recovery.start_off(),
        recovery.end_off(),
        recovery.start_seq(),
        recovery.next_seq(),
        recovery.gap(),
    )
    .map_err(WasmEngineError::Process)
}

fn process_snapshot(record: &ProcessRecord) -> Result<ProcessSnapshot, WasmEngineError> {
    let exit = record.exit().map(|status| match status {
        ExitStatus::Code(code) => HostExit::Code(code),
        ExitStatus::Signal(signal) => HostExit::Signal(signal),
    });
    ProcessSnapshot::try_new(
        record.proc(),
        record.epoch(),
        record.template().to_owned(),
        record.pid(),
        record.size().cols(),
        record.size().rows(),
        exit,
    )
    .map_err(WasmEngineError::Process)
}

/// Builds the process host port of one runner instance.
pub(crate) fn build_process_host(
    daemon: Option<&DaemonWiring>,
    templates: &[HostSpawnTemplate],
    context: Option<&RunnerContext<'_>>,
) -> Result<Box<dyn ProcessHost>, WasmEngineError> {
    match (daemon, context) {
        (Some(daemon), Some(context)) if !templates.is_empty() => {
            Ok(Box::new(daemon_host(daemon, templates, context)?))
        }
        _ => Ok(Box::new(UnavailableProcessHost)),
    }
}

fn daemon_host(
    daemon: &DaemonWiring,
    templates: &[HostSpawnTemplate],
    context: &RunnerContext<'_>,
) -> Result<DaemonProcessHost, WasmEngineError> {
    let cwd = context
        .cwd
        .clone()
        .ok_or(WasmEngineError::Process(ProcessError::InvalidTemplate))?;
    let recovery = match context.recovery {
        Some(recovery) => Some(replay_table(recovery)?),
        None => None,
    };
    let config = ProcHostConfig::try_new(
        daemon.socket.clone(),
        context.iid.as_str().to_owned(),
        templates.to_vec(),
        cwd,
        daemon.shell.clone(),
        recovery,
    )
    .map_err(|_| WasmEngineError::Process(ProcessError::InvalidTemplate))?;
    DaemonProcessHost::new(config).map_err(|_| WasmEngineError::Process(ProcessError::SpawnFailed))
}
