//! The writer thread: the single owner of the log output.

use crate::rotate::RotatingFile;
use std::io::{self, Write as _};
use std::sync::mpsc::Receiver;

/// Where the writer thread puts whole lines: the rotating file, or stdout.
pub(crate) trait LineOutput {
    /// Writes one whole line, LF included.
    fn write_line(&mut self, line: &[u8]) -> io::Result<()>;
    /// Flushes accepted lines.
    fn flush(&mut self) -> io::Result<()>;
}

impl LineOutput for RotatingFile {
    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        Self::write_line(self, line)
    }

    fn flush(&mut self) -> io::Result<()> {
        Self::flush(self)
    }
}

/// Standard output, for a component without a log directory (RB-4 of `04-relay.md`).
pub(crate) struct StdoutLines(pub(crate) io::Stdout);

impl LineOutput for StdoutLines {
    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        self.0.lock().write_all(line)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// A message to the writer thread.
pub(crate) enum Msg {
    /// One formatted line, newline included.
    Line(Vec<u8>),
    /// Flush and stop; sent by [`crate::LogGuard`] on drop.
    Shutdown,
}

/// Writes lines until shutdown or until every sender is gone. Flushes whenever the channel
/// runs empty, so an idle process has every accepted line in the file.
pub(crate) fn run(rx: Receiver<Msg>, mut file: impl LineOutput) {
    let mut errors = ErrorReport::default();
    while let Ok(first) = rx.recv() {
        let mut next = Some(first);
        while let Some(msg) = next {
            match msg {
                Msg::Line(line) => errors.check(file.write_line(&line)),
                Msg::Shutdown => {
                    errors.check(file.flush());
                    return;
                }
            }
            next = rx.try_recv().ok();
        }
        errors.check(file.flush());
    }
    errors.check(file.flush());
}

/// Reports the first write error to stderr, once: the log itself cannot carry it.
#[derive(Default)]
struct ErrorReport {
    reported: bool,
}

impl ErrorReport {
    fn check(&mut self, result: io::Result<()>) {
        if let Err(err) = result
            && !self.reported
        {
            self.reported = true;
            eprintln!("lattice-log: log write failed: {err}");
        }
    }
}
