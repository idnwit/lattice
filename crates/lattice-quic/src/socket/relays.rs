//! The relay registrations of one socket: the home relay plus one per dialed peer's relay
//! (01-transport.md, Connect sequence steps 3, 6 and 7; D49). Sans-IO: the socket drives it.

use lattice_key::{NodeId, NodeKey};
use lattice_relay_proto::{ClientEvent, IdError, RelayClient};
use lattice_transport::{HomeRelay, Registration, RelayError, RelayStatus};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

/// One registration: where the relay listens and its FSM.
#[derive(Debug)]
pub(super) struct Reg {
    addr: SocketAddr,
    client: RelayClient,
    /// Open dials through this relay. Unused for the home relay, which never ends.
    users: usize,
}

impl Reg {
    fn new(addr: SocketAddr, expected: Option<NodeId>) -> Self {
        Self {
            addr,
            client: RelayClient::new(expected),
            users: 0,
        }
    }

    /// The registration FSM.
    pub(super) fn client(&self) -> &RelayClient {
        &self.client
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
}

/// Every registration of one socket. At most one per relay address (step 8): two
/// `REGISTER`s of one NodeId at one relay replace each other's binding (Relay rule 9).
#[derive(Debug)]
pub(super) struct Relays {
    home: Reg,
    /// Registrations at dialed peers' relays (step 3). Few: one per relay in use.
    extras: Vec<Reg>,
    /// The relay that carries each peer: the one that delivered its last `RECV` (step 6),
    /// or the one a dial went through.
    routes: BTreeMap<NodeId, SocketAddr>,
}

impl Relays {
    pub(super) fn new(home: HomeRelay) -> Self {
        Self {
            home: Reg::new(home.addr(), home.relay_id()),
            extras: Vec::new(),
            routes: BTreeMap::new(),
        }
    }

    /// Moves the home registration to `relay` (specs/10-settings.md, rule 35). Returns false
    /// when nothing changes: the same relay with the id the client already holds, as after
    /// the pin it learned was written (rule 39). An unpinned `relay` at the same address is
    /// a re-pin: a fresh client clears the id and the cookie (01-transport.md, Relay rule 25).
    pub(super) fn set_home(&mut self, relay: HomeRelay) -> bool {
        let same = same_endpoint(self.home.addr, relay.addr());
        if same && relay.relay_id().is_some() && relay.relay_id() == self.home.client.relay_id() {
            return false;
        }
        // An extra at the new home address becomes the home registration when its id fits.
        let extra = self.take_extra(relay.addr());
        self.home = match extra {
            Some(reg)
                if relay
                    .relay_id()
                    .is_none_or(|id| reg.client.relay_id() == Some(id)) =>
            {
                Reg { users: 0, ..reg }
            }
            _ => Reg::new(relay.addr(), relay.relay_id()),
        };
        true
    }

    /// The registration at `addr`, home or extra.
    pub(super) fn get(&self, addr: SocketAddr) -> Option<&Reg> {
        std::iter::once(&self.home)
            .chain(&self.extras)
            .find(|r| same_endpoint(r.addr, addr))
    }

    fn get_mut(&mut self, addr: SocketAddr) -> Option<&mut Reg> {
        std::iter::once(&mut self.home)
            .chain(&mut self.extras)
            .find(|r| same_endpoint(r.addr, addr))
    }

    /// The home relay's address.
    pub(super) fn home_addr(&self) -> SocketAddr {
        self.home.addr
    }

    /// Takes one use of a registration at a dial target's relay, which the address says
    /// has key `relay_id` (step 3). A registration held there with another id refuses the
    /// dial at once (specs/02-connectivity.md, rule 23): nothing is sent.
    pub(super) fn acquire(&mut self, addr: SocketAddr, relay_id: NodeId) -> Result<(), RelayError> {
        let is_home = same_endpoint(self.home.addr, addr);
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

    /// Gives back one use taken by [`Relays::acquire`]. An extra registration with no use
    /// left ends: no more keepalives, and the relay expires it after `ttl` (step 7).
    pub(super) fn release(&mut self, addr: SocketAddr) {
        let Some(at) = self.extras.iter().position(|r| same_endpoint(r.addr, addr)) else {
            return;
        };
        let reg = self.extras.get_mut(at);
        let left = reg.map_or(0, |r| {
            r.users = r.users.saturating_sub(1);
            r.users
        });
        if left == 0 {
            self.take_extra(addr);
        }
    }

    fn take_extra(&mut self, addr: SocketAddr) -> Option<Reg> {
        let at = self
            .extras
            .iter()
            .position(|r| same_endpoint(r.addr, addr))?;
        let reg = self.extras.swap_remove(at);
        self.routes.retain(|_, via| !same_endpoint(*via, addr));
        Some(reg)
    }

    /// Sends packets to `peer` through the relay at `addr` from now on.
    pub(super) fn route(&mut self, peer: NodeId, addr: SocketAddr) {
        self.routes.insert(peer, addr);
    }

    /// Handles a relay datagram from `from`. `None` when `from` is no relay this socket
    /// holds or registers at (Paths rule 10). A `RECV` routes replies to its sender
    /// through the same relay (step 6).
    pub(super) fn on_datagram(
        &mut self,
        now: Duration,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<ClientEvent> {
        let reg = self.get_mut(from)?;
        let relay = reg.addr;
        let event = reg.client.on_datagram(now, bytes)?;
        if let ClientEvent::Packet { src, .. } = &event {
            self.routes.insert(*src, relay);
        }
        Some(event)
    }

    /// Wraps `packet` for `peer` in a `SEND` through its route, else through the home
    /// relay. Returns where to send it; `None` while neither is registered.
    pub(super) fn wrap_send(
        &self,
        peer: NodeId,
        packet: &[u8],
        out: &mut Vec<u8>,
    ) -> Option<SocketAddr> {
        let routed = self.routes.get(&peer).and_then(|addr| self.get(*addr));
        let reg = routed
            .filter(|r| r.client.is_registered())
            .unwrap_or(&self.home);
        reg.client.wrap_send(peer, packet, out)?;
        Some(reg.addr)
    }

    /// Runs every registration's timers: a due `REGISTER` or `KEEPALIVE` is pushed to
    /// `sends`. Returns the earliest next deadline, `None` when every client stopped.
    pub(super) fn drive(
        &mut self,
        now: Duration,
        key: &NodeKey,
        mut nonce: impl FnMut() -> Option<[u8; 16]>,
        ts: u64,
        sends: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) -> Option<Duration> {
        let mut next: Option<Duration> = None;
        for reg in std::iter::once(&mut self.home).chain(&mut self.extras) {
            let mut out = Vec::new();
            let c = &mut reg.client;
            if c.poll_register(now) {
                match nonce() {
                    Some(n) => c.register(key, n, ts, &mut out),
                    // The retry is already scheduled (Relay rule 13).
                    None => tracing::error!("os rng failed: REGISTER skipped"),
                }
            } else {
                c.poll_keepalive(now, &mut out);
            }
            if !out.is_empty() {
                sends.push((reg.addr, out));
            }
            if let Some(at) = c.next_deadline() {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        next
    }

    /// The home registration's status.
    pub(super) fn home_status(&self) -> RelayStatus {
        self.home.status(true)
    }

    /// Every registration's status, the home relay first.
    pub(super) fn statuses(&self) -> Vec<RelayStatus> {
        std::iter::once(self.home.status(true))
            .chain(self.extras.iter().map(|r| r.status(false)))
            .collect()
    }
}

/// Same IP (v4-mapped equals v4) and port.
pub(super) fn same_endpoint(a: SocketAddr, b: SocketAddr) -> bool {
    a.ip().to_canonical() == b.ip().to_canonical() && a.port() == b.port()
}

#[cfg(test)]
mod tests;
