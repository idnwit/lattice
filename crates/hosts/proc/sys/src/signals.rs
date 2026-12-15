use std::io;
use std::os::fd::OwnedFd;

/// The Linux `SIGINT`/`SIGTERM` listener installed before the daemon opens
/// its log or serves the socket (LP-14).
#[derive(Debug)]
pub struct StopSignals {
    fd: OwnedFd,
}

impl StopSignals {
    /// Blocks `SIGINT` and `SIGTERM` for this process and returns a
    /// nonblocking `signalfd` that becomes readable when one arrives.
    ///
    /// Call this before creating any thread so every thread inherits the
    /// blocked mask.
    ///
    /// # Errors
    ///
    /// Signal mask or `signalfd(2)` failure, or unsupported off Linux.
    pub fn install() -> io::Result<Self> {
        Ok(Self {
            fd: crate::raw::stop_signal_fd()?,
        })
    }

    /// The descriptor to poll for stop-signal readiness.
    pub fn fd(&self) -> &OwnedFd {
        &self.fd
    }

    /// Wraps a readable descriptor as a stop source, for in-process servers
    /// and tests that trigger a clean stop without process signals.
    pub fn from_fd(fd: OwnedFd) -> Self {
        Self { fd }
    }

    /// Consumes one pending stop signal. Returns `true` when `SIGINT` or
    /// `SIGTERM` was delivered.
    ///
    /// # Errors
    ///
    /// Unexpected read failures from the `signalfd`.
    pub fn take_stop(&self) -> io::Result<bool> {
        let mut buf = [0_u8; 128];
        match rustix::io::read(&self.fd, &mut buf) {
            Ok(0) => Ok(false),
            Ok(_) => Ok(true),
            Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}
