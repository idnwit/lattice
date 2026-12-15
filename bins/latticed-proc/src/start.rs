use crate::args::ServeArgs;
use crate::error::DaemonError;
use crate::paths::{self, Paths};
use crate::server::Server;
use lattice_log::{LOG_DIR_NAME, LogGuard, Stderr};
use lattice_proc_sys::StopSignals;
use std::path::Path;

/// Log component name: the binary's name (LG-1).
const LOG_COMPONENT: &str = "latticed-proc";

/// Runs the LP-13 startup order, serves until a stop signal (`Ok`) or a
/// fatal failure (`Err`), then flushes the log before returning.
pub(crate) fn run(args: &ServeArgs) -> Result<(), DaemonError> {
    let paths = paths::resolve(args)?;
    // Block SIGINT/SIGTERM before lattice-log starts its writer thread so no
    // thread can receive the default terminating action.
    let stop = StopSignals::install()
        .map_err(|error| DaemonError::sys(format!("stop signals: {error}")))?;
    let guard = init_log(&paths.data_dir)?;
    let result = serve(&paths, stop);
    match &result {
        Ok(()) => tracing::info!("latticed-proc stopped"),
        Err(error) => tracing::error!(
            code = error.code(),
            detail = error.message(),
            "latticed-proc failed"
        ),
    }
    drop(guard);
    result
}

/// Step 2: open `<data_dir>/logs/latticed-proc.jsonl` (LP-13, LP-38, LG-3).
fn init_log(data_dir: &Path) -> Result<LogGuard, DaemonError> {
    let dir = data_dir.join(LOG_DIR_NAME);
    lattice_log::init(&dir, LOG_COMPONENT, Stderr::Off)
        .map_err(|error| DaemonError::io(format!("{}: {error}", error.code())))
}

/// Steps 3 to 5: prepare runtime dir and bind, set the child subreaper, serve.
fn serve(paths: &Paths, stop: StopSignals) -> Result<(), DaemonError> {
    paths::prepare_runtime_dir(paths)?;
    let listener = paths::bind_socket_at(&paths.socket)?;
    lattice_proc_sys::set_child_subreaper()
        .map_err(|error| DaemonError::sys(format!("child subreaper: {error}")))?;
    tracing::info!("latticed-proc started");
    let mut server = Server::new(listener, stop);
    server
        .run()
        .map_err(|error| DaemonError::sys(format!("serve: {error}")))
}
