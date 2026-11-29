//! The relay registrations of one node: the home relay plus one per dialed peer's relay
//! (01-transport.md, Connect sequence steps 3, 6 and 7; D49). Each one carries its round,
//! its last `REGISTER` and its stall probes (10-netcore.md › State).

use lattice_key::NodeId;
use lattice_relay_proto::{IdError, RelayClient};
use lattice_transport::{HomeRelay, Registration, RelayError, RelayStatus, TransportError};
use std::net::SocketAddr;
use std::time::Duration;

/// Why a round is open (10-netcore.md › State).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RoundKind {
    /// A network change, a wake, a local send failure, or lost stall probes.
    Suspect,
    /// A `PONG` with a new observed address (Relay rule 16).
    Rebind,
}

/// An open round: the registration waits for the `REG_OK` of a re-registration. Its one
/// retry timer replaces the client's own (rule 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Round {
    pub(super) kind: RoundKind,
    /// The wait before the next retry: `REGISTER_FAST`, doubling up to `REGISTER_RETRY`.
    pub(super) wait: Duration,
    pub(super) retry_at: Duration,
}

/// Stall probes in progress on one registration (rule 11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Probe {
    pub(super) sent: u8,
    pub(super) next: Duration,
}

/// The last `REGISTER` sent: when, and whether a `SendFailed{unreachable}` followed it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LastRegister {
    pub(super) at: Duration,
    pub(super) failed: bool,
}

/// One registration: where the relay listens, its FSM and the `NetCore` state around it.
#[derive(Debug)]
pub(super) struct Reg {
    pub(super) addr: SocketAddr,
    pub(super) client: RelayClient,
    /// Open dials through this relay. Unused for the home relay, which never ends.
    users: usize,
    pub(super) round: Option<Round>,
    pub(super) last_register: Option<LastRegister>,
    pub(super) probe: Option<Probe>,
}

impl Reg {
    fn new(addr: SocketAddr, expected: Option<NodeId>) -> Self {
        Self {
            addr,
            client: RelayClient::new(expected),
            users: 0,
            round: None,
            last_register: None,
            probe: None,
        }
    }

    /// Status for the UI. `home` picks the code of a mismatch: the home relay's pin
    /// changed, or a peer's address disagrees (specs/02-connectivity.md, rules 22–23).
    fn status(&self, home: bool) -> RelayStatus {
        let c = &self.client;
        let registration = match (c.stopped(), c.observed()) {
            (Some(IdError::Missing), _) => Registration::Failed(RelayError::NoId),
            (Some(IdError::Mismatched), _) if home => Registration::Failed(RelayError::IdChanged),
            (Some(IdError::Mismatched), _) => Registration::Failed(RelayError::IdMismatch),
            (None, Some(observed)) => Registration::Registered {
                observed: observed.addr(),
            },
            (None, None) => Registration::Registering,
        };
        RelayStatus::new(self.addr, c.relay_id(), registration, c.rtt())
    }

    /// The earliest instant this registration needs a `Tick` (rule 12); `None` once
    /// stopped.
    pub(super) fn deadline(&self) -> Option<Duration> {
        if self.client.stopped().is_some() {
            return None;
        }
        let own = match &self.round {
            Some(r) => Some(
                self.client
                    .keepalive_deadline()
                    .map_or(r.retry_at, |k| k.min(r.retry_at)),
            ),
            None => self.client.next_deadline(),
        };
        let probe = self.probe.map(|p| p.next);
        own.into_iter().chain(probe).min()
    }
}

/// Whether a dial may use the registration at an address (01-transport.md, Connect
/// sequence step 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Ready {
    /// Registered, with the relay id in use.
    Yes(Option<NodeId>),
    /// Not yet.
    No,
    /// Never: stopped, or gone.
    Failed(TransportError),
}

/// Every registration of one node. At most one per relay address (step 8): two
/// `REGISTER`s of one NodeId at one relay replace each other's binding (Relay rule 9).
/// Direct-only mode has no home registration.
#[derive(Debug)]
pub(super) struct Relays {
    home: Option<Reg>,
    /// Registrations at dialed peers' relays (step 3). Few: one per relay in use.
    extras: Vec<Reg>,
}

impl Relays {
    pub(super) fn new(home: Option<HomeRelay>) -> Self {
        Self {
            home: home.map(|h| Reg::new(h.addr(), h.relay_id())),
            extras: Vec::new(),
        }
    }

    /// Moves the home registration to `relay` (specs/10-settings.md, rule 35). Returns false
    /// when nothing changes: the same relay with the id the client already holds, as after
    /// the pin it learned was written (rule 39). An unpinned `relay` at the same address is
    /// a re-pin: a fresh client clears the id and the cookie (01-transport.md, Relay rule 25).
    pub(super) fn set_home(&mut self, relay: HomeRelay) -> bool {
        if let Some(home) = &self.home {
            let same = same_endpoint(home.addr, relay.addr());
            if same && relay.relay_id().is_some() && relay.relay_id() == home.client.relay_id() {
                return false;
            }
        }
        // An extra at the new home address becomes the home registration when its id fits.
        let extra = self.take_extra(relay.addr());
        self.home = Some(match extra {
            Some(reg)
                if relay
                    .relay_id()
                    .is_none_or(|id| reg.client.relay_id() == Some(id)) =>
            {
                Reg { users: 0, ..reg }
            }
            _ => Reg::new(relay.addr(), relay.relay_id()),
        });
        true
    }

    /// Every registration, the home relay first.
    pub(super) fn iter(&self) -> impl Iterator<Item = &Reg> {
        self.home.iter().chain(&self.extras)
    }

    /// Every registration, the home relay first.
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = &mut Reg> {
        self.home.iter_mut().chain(&mut self.extras)
    }

    /// The registration at `addr`, home or extra.
    pub(super) fn get(&self, addr: SocketAddr) -> Option<&Reg> {
        self.iter().find(|r| same_endpoint(r.addr, addr))
    }

    pub(super) fn get_mut(&mut self, addr: SocketAddr) -> Option<&mut Reg> {
        self.iter_mut().find(|r| same_endpoint(r.addr, addr))
    }

    /// The home registration, if any.
    pub(super) fn home(&self) -> Option<&Reg> {
        self.home.as_ref()
    }

    /// Takes one use of a registration at a dial target's relay, which the address says
    /// has key `relay_id` (step 3). A registration held there with another id refuses the
    /// dial at once (specs/02-connectivity.md, rule 23): nothing is sent.
    pub(super) fn acquire(&mut self, addr: SocketAddr, relay_id: NodeId) -> Result<(), RelayError> {
        let is_home = self
            .home
            .as_ref()
            .is_some_and(|h| same_endpoint(h.addr, addr));
        match self.get_mut(addr) {
            Some(reg) if reg.client.relay_id().is_some_and(|held| held != relay_id) => {
                Err(RelayError::IdMismatch)
            }
            Some(reg) => {
                if !is_home {
                    reg.users = reg.users.saturating_add(1);
                }
                Ok(())
            }
            None => {
                let mut reg = Reg::new(addr, Some(relay_id));
                reg.users = 1;
                self.extras.push(reg);
                Ok(())
            }
        }
    }

    /// Gives back one use taken by [`Relays::acquire`]. Returns true when an extra
    /// registration with no use left ended: no more keepalives, and the relay expires it
    /// after `ttl` (step 7).
    pub(super) fn release(&mut self, addr: SocketAddr) -> bool {
        let Some(reg) = self.extras.iter_mut().find(|r| same_endpoint(r.addr, addr)) else {
            return false;
        };
        reg.users = reg.users.saturating_sub(1);
        if reg.users > 0 {
            return false;
        }
        self.take_extra(addr).is_some()
    }

    fn take_extra(&mut self, addr: SocketAddr) -> Option<Reg> {
        let at = self
            .extras
            .iter()
            .position(|r| same_endpoint(r.addr, addr))?;
        Some(self.extras.swap_remove(at))
    }

    /// Whether a dial may use the registration at `addr` now.
    pub(super) fn ready(&self, addr: SocketAddr) -> Ready {
        let Some(reg) = self.get(addr) else {
            return Ready::Failed(TransportError::Unreachable);
        };
        let c = &reg.client;
        match c.stopped() {
            Some(IdError::Mismatched) => Ready::Failed(TransportError::RelayIdMismatch),
            Some(IdError::Missing) => Ready::Failed(TransportError::RelayNoId),
            None if c.is_registered() => Ready::Yes(c.relay_id()),
            None => Ready::No,
        }
    }

    /// The error of a wait for `addr` that ran out: any id mismatch wins (rule 23).
    pub(super) fn timed_out(&self, addr: SocketAddr) -> TransportError {
        match self.get(addr) {
            Some(reg) if reg.client.id_mismatches() > 0 => TransportError::RelayIdMismatch,
            _ => TransportError::Unreachable,
        }
    }

    /// Every registration's status, the home relay first.
    pub(super) fn statuses(&self) -> Vec<RelayStatus> {
        let home = self.home.iter().map(|r| r.status(true));
        home.chain(self.extras.iter().map(|r| r.status(false)))
            .collect()
    }
}

/// Same IP (v4-mapped equals v4) and port.
pub(crate) fn same_endpoint(a: SocketAddr, b: SocketAddr) -> bool {
    a.ip().to_canonical() == b.ip().to_canonical() && a.port() == b.port()
}
