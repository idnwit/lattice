//! A node's relays as its operator sees them: where it registers and how that registration
//! stands (01-transport.md, Connect sequence; specs/02-connectivity.md, Relay). Moved from
//! `lattice-transport` (15-link.md, open question 4).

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

/// Why a relay test gave no RTT (specs/02-connectivity.md, rule 28; 15-link.md › Handle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayTestError {
    /// No home relay: relay `none`.
    NoHome,
    /// No answer within `RELAY_TEST_TIMEOUT`.
    Timeout,
    /// The home registration stopped on this relay id error.
    Stopped(RelayError),
    /// The node is gone.
    Closed,
}

impl RelayTestError {
    /// Stable code for logs and the UI; a stopped registration keeps its own code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoHome => "link.no_home",
            Self::Timeout => "relay.timeout",
            Self::Stopped(e) => e.code(),
            Self::Closed => "transport.closed",
        }
    }
}

impl std::fmt::Display for RelayTestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Self::NoHome => "no home relay",
            Self::Timeout => "the relay did not answer in time",
            Self::Stopped(_) => "the home registration stopped",
            Self::Closed => "the node is gone",
        };
        write!(f, "{what} ({})", self.code())
    }
}

impl std::error::Error for RelayTestError {}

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
    home: bool,
    rtt: Option<Duration>,
    last_ack: Option<Duration>,
}

impl RelayStatus {
    /// The status of an extra registration at `relay`: a peer's relay (specs/02-connectivity.md,
    /// rule 20).
    pub fn new(relay: SocketAddr, relay_id: Option<NodeId>, registration: Registration) -> Self {
        Self {
            relay,
            relay_id,
            registration,
            home: false,
            rtt: None,
            last_ack: None,
        }
    }

    /// The status with its relay RTT and last answer (01-transport.md, Relay rule 30).
    pub(crate) fn with_ack(self, rtt: Option<Duration>, last_ack: Option<Duration>) -> Self {
        Self {
            rtt,
            last_ack,
            ..self
        }
    }

    /// The status of the home registration at `relay` (15-link.md › Handle).
    pub fn home(relay: SocketAddr, relay_id: Option<NodeId>, registration: Registration) -> Self {
        Self {
            home: true,
            ..Self::new(relay, relay_id, registration)
        }
    }

    /// Whether this is the home relay's registration.
    pub fn is_home(&self) -> bool {
        self.home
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

    /// The latest relay RTT sample: a `KEEPALIVE` to the next `PONG`, within
    /// `RTT_SAMPLE_MAX` (specs/02-connectivity.md, rule 26). `None` before the first.
    pub fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    /// When the last `PONG` or accepted `REG_OK` came, in the link's monotonic clock: it
    /// compares only with another `last_ack` of the same link. Each answer moves it, so the
    /// home watch publishes each one (specs/02-connectivity.md, rule 25). `None` before the
    /// first.
    pub fn last_ack(&self) -> Option<Duration> {
        self.last_ack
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

    #[test]
    fn relay_test_error_codes_are_stable_and_namespaced() {
        let all = [
            RelayTestError::NoHome,
            RelayTestError::Timeout,
            RelayTestError::Stopped(RelayError::IdChanged),
            RelayTestError::Stopped(RelayError::NoId),
            RelayTestError::Closed,
        ];
        let want = [
            "link.no_home",
            "relay.timeout",
            "relay.id_changed",
            "relay.no_id",
            "transport.closed",
        ];
        assert_eq!(all.map(|e| e.code()), want);
    }
}
