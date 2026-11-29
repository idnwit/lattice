//! A node's relays as seen from above L1: where it registers and how that registration
//! stands (01-transport.md, Connect sequence; specs/02-connectivity.md, Relay).

use lattice_key::NodeId;
use std::net::SocketAddr;
use std::time::Duration;

/// A node's home relay: where it registers and where peers reach it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeRelay {
    addr: SocketAddr,
    relay_id: Option<NodeId>,
}

impl HomeRelay {
    /// A relay at `addr` whose key is `relay_id` (signed into `REGISTER`): an explicit id
    /// or a pin (specs/02-connectivity.md, rule 21).
    pub fn new(addr: SocketAddr, relay_id: NodeId) -> Self {
        Self {
            addr,
            relay_id: Some(relay_id),
        }
    }

    /// A relay at `addr` with no pin yet: its first `COOKIE` pins the id
    /// (01-transport.md, Relay rules 25–26).
    pub fn unpinned(addr: SocketAddr) -> Self {
        Self {
            addr,
            relay_id: None,
        }
    }

    /// UDP address of the relay.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The expected relay key, `None` while unpinned.
    pub fn relay_id(&self) -> Option<NodeId> {
        self.relay_id
    }
}

/// A relay id error that stopped a registration (specs/02-connectivity.md, rules 22–24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayError {
    /// The home relay showed another id than its pin, `ID_MISMATCH_LIMIT` times in a row.
    IdChanged,
    /// A peer's relay showed another id than the peer's address holds.
    IdMismatch,
    /// No pin, and the relay sends no id.
    NoId,
}

impl RelayError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::IdChanged => "relay.id_changed",
            Self::IdMismatch => "relay.id_mismatch",
            Self::NoId => "relay.no_id",
        }
    }
}

/// Where one registration stands (specs/02-connectivity.md, Relay status).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    /// No `REG_OK` yet, or the registration lapsed; `REGISTER` is being retried.
    Registering,
    /// `REG_OK` arrived: the relay sees this node at `observed`.
    Registered {
        /// This node's address as the relay saw it.
        observed: SocketAddr,
    },
    /// Stopped for good on a relay id error. A new relay or a re-pin starts over.
    Failed(RelayError),
}

/// The state of one relay registration: data for the relay status (ROADMAP M2.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayStatus {
    relay: SocketAddr,
    relay_id: Option<NodeId>,
    registration: Registration,
    rtt: Option<Duration>,
}

impl RelayStatus {
    /// The status of the registration at `relay`.
    pub fn new(
        relay: SocketAddr,
        relay_id: Option<NodeId>,
        registration: Registration,
        rtt: Option<Duration>,
    ) -> Self {
        Self {
            relay,
            relay_id,
            registration,
            rtt,
        }
    }

    /// UDP address of the relay.
    pub fn relay(&self) -> SocketAddr {
        self.relay
    }

    /// The relay id in use: expected, or pinned on first contact. `None` before that.
    pub fn relay_id(&self) -> Option<NodeId> {
        self.relay_id
    }

    /// Where the registration stands.
    pub fn registration(&self) -> Registration {
        self.registration
    }

    /// Latest relay RTT, `KEEPALIVE` to `PONG` (specs/02-connectivity.md, rule 26).
    pub fn rtt(&self) -> Option<Duration> {
        self.rtt
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_error_codes_are_stable_and_namespaced() {
        let all = [
            RelayError::IdChanged,
            RelayError::IdMismatch,
            RelayError::NoId,
        ];
        let want = ["relay.id_changed", "relay.id_mismatch", "relay.no_id"];
        assert_eq!(all.map(|e| e.code()), want);
    }
}
