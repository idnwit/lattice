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
    relay: Relay,
}

/// Where the relay endpoint comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relay {
    /// An explicit endpoint, such as the development `--relay` (DCLI-3).
    Explicit(SocketAddr),
    /// The startup config's `[relay] addr`; absent means none (PAIR-39).
    Configured,
    /// An explicit endpoint to send through, never to register at (DCLI-3).
    Through(SocketAddr),
}

impl NodeOptions {
    /// Creates runtime options from the exact pairing data directory, UDP bind
    /// endpoint, and relay endpoint. No file or socket is touched here.
    #[must_use]
    pub const fn new(data_dir: PathBuf, bind: SocketAddr, relay: SocketAddr) -> Self {
        Self {
            data_dir,
            bind,
            relay: Relay::Explicit(relay),
        }
    }

    /// Like [`Self::new`], with the relay endpoint read from the startup
    /// config snapshot's optional `[relay] addr` (PAIR-36, PAIR-41). Without
    /// one, and on a deck (PAIR-77), the node registers with no relay
    /// (PAIR-39). It still reaches peers through the relays their chains name.
    #[must_use]
    pub const fn configured(data_dir: PathBuf, bind: SocketAddr) -> Self {
        Self {
            data_dir,
            bind,
            relay: Relay::Configured,
        }
    }

    /// Like [`Self::new`], but the node never registers: it dials every
    /// pinned peer through `relay` too, without changing the config (DCLI-3).
    #[must_use]
    pub const fn through(data_dir: PathBuf, bind: SocketAddr, relay: SocketAddr) -> Self {
        Self {
            data_dir,
            bind,
            relay: Relay::Through(relay),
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

    /// Source of the relay endpoint.
    #[must_use]
    pub(crate) const fn relay(&self) -> Relay {
        self.relay
    }
}
