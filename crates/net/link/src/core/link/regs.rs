//! The link's relay registrations: the home relay and the relays its dials registered at
//! after a matching `COOKIE` (16-link-handshake.md, rules 41–47; 01-transport.md, Relay
//! rules 12–28). Each `RelayClient` owns its retry timer.

use super::origin::{Origin, Path};
use super::{Delivery, LinkCore, Transmit};
use crate::core::netcore::FailKind;
use crate::core::relay::HomeRelay;
use crate::core::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::{ClientEvent, Datagram, IdError, RelayClient, classify};
use lattice_transport::TransportError;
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

impl Regs {
    pub(super) fn new(home: Option<HomeRelay>) -> Self {
        let list = home
            .iter()
            .map(|h| Reg {
                addr: h.addr(),
                client: RelayClient::new(h.relay_id()),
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

    /// A registration at `addr` for relay `id`, after its `COOKIE` (rule 44). One held
    /// there with another id refuses.
    pub(super) fn acquire(&mut self, addr: SocketAddr, id: NodeId) -> Result<(), TransportError> {
        match self.get(addr) {
            Some(reg) if reg.client.relay_id().is_some_and(|held| held != id) => {
                Err(TransportError::RelayIdMismatch)
            }
            Some(_) => Ok(()),
            None => {
                self.list.push(Reg {
                    addr,
                    client: RelayClient::new(Some(id)),
                });
                Ok(())
            }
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
        self.list
            .iter()
            .filter_map(|r| r.client.next_deadline())
            .min()
    }

    /// 10-netcore.md, rule 18: an unreachable send makes a registration suspect.
    pub(super) fn send_failed(&mut self, now: Duration, to: SocketAddr, kind: FailKind) {
        if kind == FailKind::Unreachable
            && let Some(reg) = self.get_mut(to)
            && !reg.client.retrying()
        {
            reg.client.suspect(now);
        }
    }

    pub(super) fn suspect_all(&mut self, now: Duration) {
        for reg in &mut self.list {
            reg.client.suspect(now);
        }
    }

    /// The relay error of a stopped registration at `addr`.
    pub(super) fn stopped(&self, addr: SocketAddr) -> Option<TransportError> {
        Some(match self.get(addr)?.client.stopped()? {
            IdError::Mismatched => TransportError::RelayIdMismatch,
            IdError::Missing => TransportError::RelayNoId,
        })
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
            ClientEvent::Stopped(e) => {
                tracing::debug!(%relay, error = ?e, "link registration stopped")
            }
            ClientEvent::RegisterDue
            | ClientEvent::IdLearned { .. }
            | ClientEvent::AddrChanged { .. }
            | ClientEvent::Pong => {}
        }
        None
    }

    /// An accepted `REG_OK`: dials through `relay` send their `INIT` now (rules 42, 44),
    /// waiting sessions are answered (rule 47), and held peers routed through it rekey
    /// when due (rule 24).
    fn registered(&mut self, now: Duration, relay: SocketAddr) {
        let path = Path::relay(relay);
        self.dial_leg_up(now, path);
        self.answer_waits(now);
        self.rekey_held(now, |p| p.paths.contains(&path));
    }
}
