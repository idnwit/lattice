//! The writer thread: the single owner of the log file.

use crate::rotate::RotatingFile;
use std::io;
use std::sync::mpsc::Receiver;

/// A message to the writer thread.
pub(crate) enum Msg {
    /// One formatted line, newline included.
    Line(Vec<u8>),
    /// Flush and stop; sent by [`crate::LogGuard`] on drop.
    Shutdown,
}

/// Writes lines until shutdown or until every sender is gone. Flushes whenever the channel
/// runs empty, so an idle process has every accepted line in the file.
pub(crate) fn run(rx: Receiver<Msg>, mut file: RotatingFile) {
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

/// Reports the first file error to stderr, once: the log itself cannot carry it.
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
            eprintln!("lattice-log: log file write failed: {err}");
        }
    }
}
