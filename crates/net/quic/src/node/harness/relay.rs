//! A relay in the harness pipe: an in-process `RelayEngine` (12-node.md, rule 23).

use super::key;
use lattice_relay_proto::{DEFAULT_TTL, RelayEngine};
use lattice_transport::HomeRelay;
use std::net::SocketAddr;

/// A relay in the pipe.
pub(in crate::node) struct Relay {
    pub(in crate::node) addr: SocketAddr,
    pub(in crate::node) seed: u8,
    pub(in crate::node) engine: RelayEngine,
    /// Down: it drops everything it gets.
    pub(in crate::node) down: bool,
}

impl Relay {
    pub(in crate::node) fn new(addr: SocketAddr, seed: u8) -> Self {
        let engine = RelayEngine::new(key(seed).node_id(), DEFAULT_TTL, [seed; 32]);
        Self {
            addr,
            seed,
            engine,
            down: false,
        }
    }

    /// Its home relay config, pinned.
    pub(in crate::node) fn home(&self) -> HomeRelay {
        HomeRelay::new(self.addr, key(self.seed).node_id())
    }

    /// A process restart: every token is forgotten (S8).
    pub(in crate::node) fn restart(&mut self) {
        let id = key(self.seed).node_id();
        self.engine = RelayEngine::new(id, DEFAULT_TTL, [self.seed.wrapping_add(1); 32]);
    }
}
