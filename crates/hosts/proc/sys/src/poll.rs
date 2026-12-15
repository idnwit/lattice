use std::io;
use std::time::Duration;

pub use rustix::event::{PollFd, PollFlags};

/// Waits for events on `fds`, optionally up to `timeout`.
///
/// A `timeout` of `None` waits forever; `Some(Duration::ZERO)` checks without
/// blocking. Returns the number of ready descriptors, or an OS error, with
/// interrupts reported as [`io::ErrorKind::Interrupted`].
///
/// # Errors
///
/// Any `poll(2)` failure.
pub fn poll(fds: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<usize> {
    let timespec = timeout.map(|duration| {
        let secs = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
        rustix::event::Timespec {
            tv_sec: secs,
            tv_nsec: duration.subsec_nanos().into(),
        }
    });
    rustix::event::poll(fds, timespec.as_ref()).map_err(Into::into)
}
