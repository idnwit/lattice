use std::net::SocketAddr;
use std::path::{Path, PathBuf};

/// Construction input for one reusable node runtime.
///
/// Socket addresses are already IP literals by type. A zero UDP port means an
/// ephemeral local port, which is appropriate for short-lived probe nodes; a
/// fixed serving CLI can enforce its stricter nonzero-port grammar above this
/// library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeOptions {
    data_dir: PathBuf,
    bind: SocketAddr,
    relay: SocketAddr,
}

impl NodeOptions {
    /// Creates runtime options from the exact pairing data directory, UDP bind
    /// endpoint, and relay endpoint. No file or socket is touched here.
    #[must_use]
    pub const fn new(data_dir: PathBuf, bind: SocketAddr, relay: SocketAddr) -> Self {
        Self {
            data_dir,
            bind,
            relay,
        }
    }

    /// Exact pairing data directory.
    #[must_use]
    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// UDP endpoint to bind.
    #[must_use]
    pub(crate) const fn bind(&self) -> SocketAddr {
        self.bind
    }

    /// Configured relay endpoint.
    #[must_use]
    pub(crate) const fn relay(&self) -> SocketAddr {
        self.relay
    }
}
