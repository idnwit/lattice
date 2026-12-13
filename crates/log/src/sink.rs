//! The non-blocking writer: formatted lines go into a bounded channel to the writer thread.
//!
//! Each line is cut to the line bound before it is queued (`crate::bound`).
//!
//! Drop policy: when the channel holds `LOG_BUFFER_LINES` lines, a new line is dropped
//! at once; the logging thread never waits for the disk. After shutdown, lines are dropped too.

use crate::bound::bound_line;
use crate::worker::Msg;
use std::io;
use std::sync::mpsc::{SyncSender, TrySendError};
use tracing_subscriber::fmt::MakeWriter;

/// Hands each formatted event to the writer thread without blocking.
pub(crate) struct LineSink {
    tx: SyncSender<Msg>,
    max_line_bytes: usize,
}

impl LineSink {
    /// A sink sending lines of at most `max_line_bytes` into `tx`.
    pub(crate) fn new(tx: SyncSender<Msg>, max_line_bytes: usize) -> Self {
        Self { tx, max_line_bytes }
    }
}

impl<'a> MakeWriter<'a> for LineSink {
    type Writer = LineWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        LineWriter {
            sink: self,
            buf: Vec::new(),
        }
    }
}

/// Collects one formatted event and sends it as one line when dropped.
pub(crate) struct LineWriter<'a> {
    sink: &'a LineSink,
    buf: Vec<u8>,
}

impl io::Write for LineWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LineWriter<'_> {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let line = bound_line(std::mem::take(&mut self.buf), self.sink.max_line_bytes);
        match self.sink.tx.try_send(Msg::Line(line)) {
            Ok(()) => {}
            // Drop policy: a full buffer sheds the new line rather than block the caller.
            Err(TrySendError::Full(_)) => {}
            // The guard was dropped and the writer stopped: nothing can store the line.
            Err(TrySendError::Disconnected(_)) => {}
        }
    }
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
