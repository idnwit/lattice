//! `SIGINT` and `SIGTERM` as the stop request of LD-18.

use crate::error::DaemonError;

/// The stop signals, installed before the socket is bound.
pub(crate) struct StopSignals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

impl StopSignals {
    /// Installs the handlers; needs a tokio runtime context.
    #[cfg(unix)]
    pub(crate) fn install() -> Result<Self, DaemonError> {
        use tokio::signal::unix::{SignalKind, signal};
        let install =
            |kind| signal(kind).map_err(|error| DaemonError::io(format!("signal: {error}")));
        Ok(Self {
            interrupt: install(SignalKind::interrupt())?,
            terminate: install(SignalKind::terminate())?,
        })
    }

    /// Installs nothing: Ctrl-C is awaited directly.
    #[cfg(not(unix))]
    pub(crate) fn install() -> Result<Self, DaemonError> {
        Ok(Self {})
    }

    /// Completes at the first stop signal. Cancel-safe.
    #[cfg(unix)]
    pub(crate) async fn recv(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => tracing::info!(signal = "SIGINT", "latticed stopping"),
            _ = self.terminate.recv() => tracing::info!(signal = "SIGTERM", "latticed stopping"),
        }
    }

    /// Completes at the first Ctrl-C.
    #[cfg(not(unix))]
    pub(crate) async fn recv(&mut self) {
        // Err: no Ctrl-C handler could be installed; stopping is the safe outcome.
        tokio::signal::ctrl_c().await.ok();
        tracing::info!(signal = "ctrl-c", "latticed stopping");
    }
}
