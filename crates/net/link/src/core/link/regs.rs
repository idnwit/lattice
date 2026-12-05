//! The link's relay registrations: the home relay and the relays its dials registered at
//! after a matching `COOKIE` (16-link-handshake.md, rules 41–47; 01-transport.md, Relay
//! rules 12–22). Each `RelayClient` owns its retry timer.

use super::origin::{Origin, Path};
use super::{Delivery, LinkCore, Transmit};
use crate::core::FailKind;
use crate::core::relay::{HomeRelay, Registration, RelayStatus};
use crate::core::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::{ClientEvent, Datagram, RelayClient, classify};
use std::net::SocketAddr;
use std::time::Duration;

/// One registration.
#[derive(Debug)]
pub(super) struct Reg {
    pub(super) addr: SocketAddr,
    pub(super) client: RelayClient,
}

/// Every registration of the link, at most one per relay address.
#[derive(Debug)]
pub(super) struct Regs {
    list: Vec<Reg>,
    home: Option<SocketAddr>,
}

impl Reg {
    /// The UI status.
    fn status(&self, home: bool) -> RelayStatus {
        let c = &self.client;
        let registration = match c.observed() {
            Some(observed) => Registration::Registered {
                observed: observed.addr(),
            },
            None => Registration::Registering,
        };
        let status = if home {
            RelayStatus::home(self.addr, registration)
        } else {
            RelayStatus::new(self.addr, registration)
        };
        status.with_ack(c.rtt(), c.last_ack())
    }
}

impl Regs {
    pub(super) fn new(home: Option<HomeRelay>) -> Self {
        let list = home
            .iter()
            .map(|h| Reg {
                addr: h.addr(),
                client: RelayClient::new(),
            })
            .collect();
        Self {
            list,
            home: home.map(|h| h.addr()),
        }
    }

    fn get(&self, addr: SocketAddr) -> Option<&Reg> {
        self.list.iter().find(|r| same_endpoint(r.addr, addr))
    }

    fn get_mut(&mut self, addr: SocketAddr) -> Option<&mut Reg> {
        self.list.iter_mut().find(|r| same_endpoint(r.addr, addr))
    }

    /// Whether the registration at `relay` holds a token (rule 47).
    pub(super) fn registered(&self, relay: SocketAddr) -> bool {
        self.get(relay).is_some_and(|r| r.client.is_registered())
    }

    /// A registration at `addr`, after its `COOKIE` (rule 44). One held there stays.
    pub(super) fn acquire(&mut self, addr: SocketAddr) {
        if self.get(addr).is_none() {
            self.list.push(Reg {
                addr,
                client: RelayClient::new(),
            });
        }
    }

    /// Ends every extra registration `used` does not name (rule 47): the home relay stays.
    pub(super) fn prune(&mut self, used: impl Fn(SocketAddr) -> bool) {
        let home = self.home;
        self.list
            .retain(|r| home.is_some_and(|h| same_endpoint(h, r.addr)) || used(r.addr));
    }

    /// `bytes` in a `SEND` to `node` through `relay`, while it holds a token (rule 47).
    pub(super) fn wrap(&self, relay: SocketAddr, node: NodeId, bytes: &[u8]) -> Option<Transmit> {
        let reg = self.get(relay)?;
        let mut out = Vec::new();
        reg.client.wrap_send(node, bytes, &mut out)?;
        Some(Transmit {
            to: reg.addr,
            bytes: out,
        })
    }

    pub(super) fn deadline(&self) -> Option<Duration> {
        self.list.iter().map(|r| r.client.next_deadline()).min()
    }

    /// 10-netcore.md, rule 18: an unreachable send makes a registration suspect.
    pub(super) fn send_failed(&mut self, now: Duration, to: SocketAddr, kind: FailKind) {
        if kind == FailKind::Unreachable {
            self.suspect_idle(now, to);
        }
    }

    /// Makes the registration at `addr` suspect unless it retries already: then its
    /// `SendFailed`s already counted (13-path-control.md, rule 17).
    pub(super) fn suspect_idle(&mut self, now: Duration, addr: SocketAddr) {
        if let Some(reg) = self.get_mut(addr)
            && !reg.client.retrying()
        {
            reg.client.suspect(now);
        }
    }

    /// The home relay's address; `None` in direct-only mode, relay `none`.
    pub(super) fn home(&self) -> Option<SocketAddr> {
        self.home
    }

    /// Registers at `relay` from now on, or at no home relay (specs/features/settings.md,
    /// rules 29a, 35). `None` ends the home registration: it stays as an extra until
    /// [`Regs::prune`] finds it unused (15-link.md › Handle). Returns whether the home
    /// changed.
    pub(super) fn set_home(&mut self, relay: Option<HomeRelay>) -> bool {
        match relay {
            Some(relay) => self.move_home(relay),
            None => self.home.take().is_some(),
        }
    }

    /// The same relay changes nothing; an extra at the new address becomes the home
    /// registration.
    fn move_home(&mut self, relay: HomeRelay) -> bool {
        if self.home.is_some_and(|h| same_endpoint(h, relay.addr())) {
            return false;
        }
        let old = self.home.replace(relay.addr());
        self.list
            .retain(|r| !old.is_some_and(|o| same_endpoint(o, r.addr)));
        if self.get(relay.addr()).is_none() {
            self.list.insert(
                0,
                Reg {
                    addr: relay.addr(),
                    client: RelayClient::new(),
                },
            );
        }
        true
    }

    /// Every registration's status, the home relay first (specs/core/01-connectivity.md, Relay
    /// status).
    pub(super) fn statuses(&self) -> Vec<RelayStatus> {
        let is_home = |r: &Reg| self.home.is_some_and(|h| same_endpoint(h, r.addr));
        let home = self.list.iter().filter(|r| is_home(r));
        let extras = self.list.iter().filter(|r| !is_home(r));
        home.map(|r| r.status(true))
            .chain(extras.map(|r| r.status(false)))
            .collect()
    }

    pub(super) fn suspect_all(&mut self, now: Duration) {
        for reg in &mut self.list {
            reg.client.suspect(now);
        }
    }

    /// A `KEEPALIVE` to `addr` now, while registered there (specs/core/01-connectivity.md,
    /// rule 28).
    pub(super) fn keepalive_now(&mut self, now: Duration, addr: SocketAddr) -> Option<Transmit> {
        let reg = self.get_mut(addr)?;
        let mut bytes = Vec::new();
        reg.client
            .keepalive_now(now, &mut bytes)
            .then_some(Transmit {
                to: reg.addr,
                bytes,
            })
    }

    /// A `REGISTER` to `addr` is due now (specs/core/01-connectivity.md, rule 28).
    pub(super) fn register_now(&mut self, now: Duration, addr: SocketAddr) {
        if let Some(reg) = self.get_mut(addr) {
            reg.client.suspect(now);
        }
    }
}

impl LinkCore {
    /// Due `REGISTER`s and `KEEPALIVE`s, on each client's own timers.
    pub(super) fn drive_regs(&mut self, now: Duration) {
        let wall = self.wall_at(now);
        for reg in &mut self.regs.list {
            if reg.client.poll_register(now) {
                let Some(nonce) = self.draw.bytes() else {
                    tracing::error!("os rng failed: REGISTER skipped");
                    continue;
                };
                let mut bytes = Vec::new();
                reg.client
                    .register(&self.key, nonce, wall / 1000, &mut bytes);
                self.transmits.push_back(Transmit {
                    to: reg.addr,
                    bytes,
                });
            }
            let mut bytes = Vec::new();
            if reg.client.poll_keepalive(now, &mut bytes) {
                self.transmits.push_back(Transmit {
                    to: reg.addr,
                    bytes,
                });
            }
        }
    }

    /// A relay message: from a registration (rule 41), or a `COOKIE` answering a dial's
    /// probe (rule 44).
    pub(super) fn relay_datagram(
        &mut self,
        now: Duration,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<Delivery> {
        let event = self
            .regs
            .get_mut(from)
            .and_then(|reg| reg.client.on_datagram(now, bytes));
        let Some(event) = event else {
            self.probe_answered(now, from, bytes);
            return None;
        };
        let relay = self.regs.get(from)?.addr;
        self.home_heard(now, relay, &event);
        match event {
            ClientEvent::Packet { src, packet } => {
                let payload = bytes.get(packet.clone())?;
                let origin = Origin::relayed(relay, src);
                match classify(payload) {
                    Datagram::Peer => self.frame(now, origin, payload),
                    Datagram::Quic => return self.admit_quic(now, origin, packet),
                    Datagram::Relay | Datagram::Unknown => {}
                }
            }
            ClientEvent::Registered { .. } => self.registered(now, relay),
            ClientEvent::RegisterDue | ClientEvent::AddrChanged { .. } | ClientEvent::Pong => {}
        }
        None
    }

    /// An accepted `REG_OK`: dials through `relay` send their `INIT` now (rules 42, 44),
    /// waiting sessions are answered (rule 47), held peers routed through it rekey when due
    /// (rule 24), and are pinged and poked (13-path-control.md, rule 19); connected ones get
    /// our candidates (13-path-control.md, rule 28).
    fn registered(&mut self, now: Duration, relay: SocketAddr) {
        let path = Path::relay(relay);
        self.dial_leg_up(now, path);
        self.answer_waits(now);
        self.rekey_held(now, |p| p.paths.contains(&path));
        self.ping_routed(now, relay);
        let routed: Vec<NodeId> = self
            .peers
            .iter()
            .filter(|(_, p)| p.connections > 0 && p.paths.contains(&path))
            .map(|(n, _)| *n)
            .collect();
        for node in routed {
            self.announce(now, node);
        }
    }
}
