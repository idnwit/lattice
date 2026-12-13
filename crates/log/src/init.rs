//! Process-wide installation: the subscriber, the writer thread, and the guard.

use crate::InitError;
use crate::limits::{LOG_BUFFER_LINES, LOG_DEFAULT_LEVEL, Limits};
use crate::naming::Component;
use crate::owner_only;
use crate::rotate::RotatingFile;
use crate::sink::LineSink;
use crate::worker::{self, LineOutput, Msg, StdoutLines};
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use tracing::Dispatch;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::{Registry, fmt};

/// Whether log lines are also printed to stderr for a human.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stderr {
    /// Only the log file receives lines.
    #[default]
    Off,
    /// Lines are also written to stderr as plain text, synchronously.
    Human,
}

/// Keeps the writer thread alive. Dropping it flushes accepted lines and stops the thread;
/// later events are dropped. Hold it until the process exits.
#[must_use = "dropping the guard stops writing the log file"]
pub struct LogGuard {
    tx: SyncSender<Msg>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        // Err: the writer already stopped after its last flush; nothing is left to flush.
        self.tx.send(Msg::Shutdown).ok();
        if let Some(worker) = self.worker.take() {
            // Err: the writer panicked; its file handle is closed and no lines can be saved.
            worker.join().ok();
        }
    }
}

/// Installs the process-wide `tracing` subscriber writing JSON lines at `INFO` and above to
/// `<dir>/<component>.jsonl`, creating `dir` owner-only if absent, with size-based rotation
/// (README; `docs/specs/operations/02-logs.md`). A symlinked or non-owner-only directory or
/// active file fails (LG-17, LG-18).
///
/// A second call fails with [`InitError::AlreadyInitialized`] before touching any file, and
/// the first installation keeps running. Any other error comes after installation: the
/// subscriber then drops every event, and the component must stop (LG-3).
pub fn init(dir: &Path, component: &str, stderr: Stderr) -> Result<LogGuard, InitError> {
    let component = Component::try_new(component)?;
    let limits = Limits::DEFAULT;
    let (dispatch, tx, rx) = subscriber(stderr, limits.max_line_bytes, LOG_BUFFER_LINES);
    tracing::dispatcher::set_global_default(dispatch)
        .map_err(|_already_set| InitError::AlreadyInitialized)?;
    // Events from here on queue in the channel until the writer starts.
    start(dir, component, limits, tx, rx)
}

/// Installs the process-wide `tracing` subscriber writing the same JSON lines as [`init`] to
/// stdout instead of a file, for a component that was given no log directory (RB-4 of
/// `docs/specs/operations/04-relay.md`). Nothing goes to stderr but a write-failure notice.
///
/// Lines pass the same bounded channel, line bound, and drop policy; a failed stdout write is
/// reported once on stderr and never stops the component (LG-13).
pub fn init_stdout() -> Result<LogGuard, InitError> {
    let limits = Limits::DEFAULT;
    let (dispatch, tx, rx) = subscriber(Stderr::Off, limits.max_line_bytes, LOG_BUFFER_LINES);
    tracing::dispatcher::set_global_default(dispatch)
        .map_err(|_already_set| InitError::AlreadyInitialized)?;
    spawn_writer(tx, rx, StdoutLines(io::stdout()))
}

/// Builds the subscriber and starts its writer thread without installing it.
#[cfg(test)]
pub(crate) fn build(
    dir: &Path,
    component: &str,
    stderr: Stderr,
    limits: Limits,
    capacity: usize,
) -> Result<(Dispatch, LogGuard), InitError> {
    let component = Component::try_new(component)?;
    let (dispatch, tx, rx) = subscriber(stderr, limits.max_line_bytes, capacity);
    let guard = start(dir, component, limits, tx, rx)?;
    Ok((dispatch, guard))
}

/// The subscriber and the bounded channel its file layer sends lines into.
fn subscriber(
    stderr: Stderr,
    max_line_bytes: usize,
    capacity: usize,
) -> (Dispatch, SyncSender<Msg>, Receiver<Msg>) {
    let (tx, rx) = sync_channel(capacity);
    let file_layer = fmt::layer()
        .json()
        .with_current_span(false)
        .with_span_list(false)
        .with_writer(LineSink::new(tx.clone(), max_line_bytes));
    let stderr_layer = match stderr {
        Stderr::Off => None,
        Stderr::Human => Some(fmt::layer().with_writer(io::stderr)),
    };
    let subscriber = Registry::default()
        .with(file_layer)
        .with(stderr_layer)
        .with(LevelFilter::from_level(LOG_DEFAULT_LEVEL));
    (Dispatch::new(subscriber), tx, rx)
}

/// Checks the directory and every owned file, then starts the writer thread draining `rx`.
fn start(
    dir: &Path,
    component: Component,
    limits: Limits,
    tx: SyncSender<Msg>,
    rx: Receiver<Msg>,
) -> Result<LogGuard, InitError> {
    owner_only::prepare_dir(dir)?;
    // Every owned name, rotated ones included: rotation renames and deletes them (LG-17, LG-18).
    for index in 0..limits.max_files.max(1) {
        owner_only::check_file(&component.path(dir, index))?;
    }
    let file = RotatingFile::open(dir, component, limits).map_err(InitError::Io)?;
    spawn_writer(tx, rx, file)
}

/// Starts the writer thread draining `rx` into `output`.
fn spawn_writer(
    tx: SyncSender<Msg>,
    rx: Receiver<Msg>,
    output: impl LineOutput + Send + 'static,
) -> Result<LogGuard, InitError> {
    let worker = thread::Builder::new()
        .name("lattice-log".to_owned())
        .spawn(move || worker::run(rx, output))
        .map_err(InitError::Io)?;
    Ok(LogGuard {
        tx,
        worker: Some(worker),
    })
}
