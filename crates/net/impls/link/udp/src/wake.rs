//! The cross-thread wake for an owner blocked in [`crate::UdpIo::wait`].

use std::sync::Arc;

/// Ends the current or next [`crate::UdpIo::wait`] of one socket's owner.
///
/// Cloneable and cheap; ringing it from any thread is wait-free. Rings
/// coalesce: many rings before the owner waits end one wait.
#[derive(Debug, Clone)]
pub struct UdpWake {
    waker: Arc<mio::Waker>,
}

impl UdpWake {
    pub(crate) const fn new(waker: Arc<mio::Waker>) -> Self {
        Self { waker }
    }

    /// Ends the owner's wait.
    pub fn wake(&self) {
        // A failed ring means the poller is gone: the owner has stopped
        // waiting, so there is nobody left to wake.
        match self.waker.wake() {
            Ok(()) | Err(_) => {}
        }
    }
}
