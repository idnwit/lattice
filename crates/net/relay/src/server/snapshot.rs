//! The read-only view behind the status page (RB-25).

use std::net::SocketAddr;

/// One registered worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerStatus<P> {
    pub(super) peer: P,
    pub(super) address: SocketAddr,
    pub(super) sent: u64,
    pub(super) received: u64,
    pub(super) clients: Vec<ClientStatus>,
}

impl<P> WorkerStatus<P> {
    /// Worker identity.
    #[must_use]
    pub const fn peer(&self) -> &P {
        &self.peer
    }

    /// Address the relay sees.
    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    /// Datagrams from this worker that the relay forwarded.
    #[must_use]
    pub const fn sent(&self) -> u64 {
        self.sent
    }

    /// Datagrams that the relay forwarded to this worker.
    #[must_use]
    pub const fn received(&self) -> u64 {
        self.received
    }

    /// Remembered clients of this worker.
    #[must_use]
    pub fn clients(&self) -> &[ClientStatus] {
        &self.clients
    }
}

/// One remembered client of a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientStatus {
    pub(super) address: SocketAddr,
    pub(super) sent: u64,
    pub(super) received: u64,
}

impl ClientStatus {
    /// Address the relay sees.
    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    /// Datagrams from this client that the relay forwarded.
    #[must_use]
    pub const fn sent(&self) -> u64 {
        self.sent
    }

    /// Datagrams that the relay forwarded to this client.
    #[must_use]
    pub const fn received(&self) -> u64 {
        self.received
    }
}
