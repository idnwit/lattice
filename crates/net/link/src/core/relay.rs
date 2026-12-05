//! A node's relays as its operator sees them: where it registers and how that registration
//! stands (01-transport.md, Connect sequence; specs/core/01-connectivity.md, Relay). Moved from
//! `lattice-transport` (15-link.md, open question 4).

use std::net::SocketAddr;
use std::time::Duration;

/// A node's home relay: where it registers and where peers reach it first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HomeRelay {
    addr: SocketAddr,
}

impl HomeRelay {
    /// A relay at `addr`. A relay has no id (D65; specs/core/01-connectivity.md, rule 21).
    pub fn new(addr: SocketAddr) -> Self {
        Self { addr }
    }

    /// UDP address of the relay.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

/// Why a relay test gave no RTT (specs/core/01-connectivity.md, rule 28; 15-link.md › Handle).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayTestError {
    /// No home relay: relay `none`.
    NoHome,
    /// No answer within `RELAY_TEST_TIMEOUT`.
    Timeout,
    /// The node is gone.
    Closed,
}

impl RelayTestError {
    /// Stable code for logs and the UI.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoHome => "link.no_home",
            Self::Timeout => "relay.timeout",
            Self::Closed => "transport.closed",
        }
    }
}

impl std::fmt::Display for RelayTestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = match self {
            Self::NoHome => "no home relay",
            Self::Timeout => "the relay did not answer in time",
            Self::Closed => "the node is gone",
        };
        write!(f, "{what} ({})", self.code())
    }
}

impl std::error::Error for RelayTestError {}

/// Where one registration stands (specs/core/01-connectivity.md, Relay status).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registration {
    /// No `REG_OK` yet, or the registration lapsed; `REGISTER` is being retried.
    Registering,
    /// `REG_OK` arrived: the relay sees this node at `observed`.
    Registered {
        /// This node's address as the relay saw it.
        observed: SocketAddr,
    },
}

/// The state of one relay registration: data for the relay status (ROADMAP M2.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelayStatus {
    relay: SocketAddr,
    registration: Registration,
    home: bool,
    rtt: Option<Duration>,
    last_ack: Option<Duration>,
}

impl RelayStatus {
    /// The status of an extra registration at `relay`: a peer's relay (specs/core/01-connectivity.md,
    /// rule 20).
    pub fn new(relay: SocketAddr, registration: Registration) -> Self {
        Self {
            relay,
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
    pub fn home(relay: SocketAddr, registration: Registration) -> Self {
        Self {
            home: true,
            ..Self::new(relay, registration)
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

    /// Where the registration stands.
    pub fn registration(&self) -> Registration {
        self.registration
    }

    /// The latest relay RTT sample: a `KEEPALIVE` to the next `PONG`, within
    /// `RTT_SAMPLE_MAX` (specs/core/01-connectivity.md, rule 26). `None` before the first.
    pub fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    /// When the last `PONG` or accepted `REG_OK` came, in the link's monotonic clock: it
    /// compares only with another `last_ack` of the same link. Each answer moves it, so the
    /// home watch publishes each one (specs/core/01-connectivity.md, rule 25). `None` before the
    /// first.
    pub fn last_ack(&self) -> Option<Duration> {
        self.last_ack
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_test_error_codes_are_stable_and_namespaced() {
        let all = [
            RelayTestError::NoHome,
            RelayTestError::Timeout,
            RelayTestError::Closed,
        ];
        let want = ["link.no_home", "relay.timeout", "transport.closed"];
        assert_eq!(all.map(|e| e.code()), want);
    }
}
