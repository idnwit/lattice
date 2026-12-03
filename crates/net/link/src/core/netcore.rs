//! `NetCore`: the sans-IO connection core of a node (10-netcore.md; D55).
//!
//! It owns the relay registrations (home plus each dialed peer's relay), the path of every
//! peer with the peer ping (13-path-control.md; D58), and wake detection. Each
//! registration's `RelayClient` owns its one retry timer. `Node` is its only caller (D56):
//! four events in, two actions out, one event at a time through `&mut self`.
//!
//! No I/O and no clock: every event carries `now` (monotonic, since the node started) and
//! `wall` (UNIX ms). Nonces come from an injected source: the OS CSPRNG in production, a
//! seed in tests (.rules/verification.md, rule 2).

mod config;
#[cfg(any(test, feature = "harness"))]
mod inspect;
mod nonce;
mod path;
mod peer;
mod relays;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_ping;
#[cfg(test)]
mod tests_props;
#[cfg(test)]
mod tests_relays;
#[cfg(test)]
mod tests_retry;
#[cfg(test)]
mod tests_scenarios;

use crate::core::relay::HomeRelay;
use crate::core::{MAX_PEERS, same_endpoint};
use lattice_key::{NodeId, NodeKey};
use lattice_relay_proto::ClientEvent;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

pub use nonce::Nonces;
use peer::Peer;
pub use relays::Ready;
use relays::{Reg, Relays};

/// The node tick: every path of every peer gets a `PEER_PING` (13-path-control.md, rule 13;
/// proposed).
pub(crate) const TICK: Duration = Duration::from_secs(1);
/// A clock jump this large is a wake (rule 9; proposed).
pub(crate) const WAKE_JUMP: Duration = Duration::from_secs(5);

/// The kind of a UDP send error (10-netcore.md › Events in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailKind {
    /// `ENETUNREACH`, `EHOSTUNREACH`, `EADDRNOTAVAIL`, `ENETDOWN`: the interface is gone.
    Unreachable,
    /// Anything else, for example `ENOBUFS`.
    Other,
}

impl FailKind {
    /// The kind of an I/O error.
    pub fn of(kind: std::io::ErrorKind) -> Self {
        use std::io::ErrorKind as K;
        match kind {
            K::NetworkUnreachable | K::HostUnreachable | K::AddrNotAvailable | K::NetworkDown => {
                Self::Unreachable
            }
            _ => Self::Other,
        }
    }
}

/// One event in (10-netcore.md › Events in).
#[derive(Debug, Clone, Copy)]
pub enum Event<'a> {
    /// A datagram the node read whose first byte names a relay message.
    Recv {
        /// The datagram's source.
        from: SocketAddr,
        /// The whole datagram.
        bytes: &'a [u8],
    },
    /// The deadline passed: the next tick or a relay timer.
    Tick,
    /// An OS path change or a wake, from the host.
    NetworkChanged,
    /// A UDP send failed, other than `WouldBlock`.
    SendFailed {
        /// The send's destination.
        to: SocketAddr,
        /// The error's kind.
        kind: FailKind,
    },
}

/// A peer's link as `NetCore` sees it (10-netcore.md › Actions out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// The peer.
    pub peer: NodeId,
    /// The relay the current path goes through: the path is `(relay, via)`.
    pub via: SocketAddr,
    /// The current path's RTT from pings; zero before its first sample
    /// (13-path-control.md, rule 16).
    pub rtt: Duration,
    /// From peer pings: false while no path is alive, true again at the next `PEER_PONG`
    /// (10-netcore.md › Invariants).
    pub healthy: bool,
    /// Ping each connection to `peer` (12-node.md, rule 13).
    pub poke: bool,
}

/// One action out, executed in order (rule 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// One UDP send.
    Send {
        /// The destination.
        to: SocketAddr,
        /// The datagram.
        bytes: Vec<u8>,
    },
    /// New route or health of a peer.
    Status(Status),
}

/// What one event gave.
#[derive(Debug, Default)]
pub struct Step {
    /// The actions, in order.
    pub actions: Vec<Action>,
    /// A `RECV` of QUIC: the packet from `src` at this range of the datagram.
    pub packet: Option<(NodeId, Range<usize>)>,
}

/// The clock of the previous event, for wake detection (rule 9).
#[derive(Debug, Clone, Copy)]
struct Last {
    now: Duration,
    wall_ms: u64,
}

/// The sans-IO connection core of one node (10-netcore.md › State).
pub struct NetCore {
    key: Arc<NodeKey>,
    relays: Relays,
    peers: BTreeMap<NodeId, Peer>,
    last: Option<Last>,
    nonces: Nonces,
    /// The random base of every `PEER_PING` `t` (13-path-control.md, rule 1).
    base: u64,
    /// The next ping tick, while a peer is tracked.
    next_tick: Option<Duration>,
    /// Send errors of kind `other`, for logs (rule 19).
    other_failures: u64,
    out: Vec<Action>,
}

/// What a step needs besides the registrations: the key, the nonces, the actions.
struct Ctx<'a> {
    now: Duration,
    wall_ms: u64,
    key: &'a NodeKey,
    nonces: &'a mut Nonces,
    base: u64,
    out: &'a mut Vec<Action>,
}

impl NetCore {
    /// A core registering at `home` (none in direct-only mode), signing with `key`.
    pub fn new(key: Arc<NodeKey>, home: Option<HomeRelay>, mut nonces: Nonces) -> Self {
        let base = nonces
            .next()
            .and_then(|n| {
                n.split_first_chunk::<8>()
                    .map(|(h, _)| u64::from_be_bytes(*h))
            })
            .unwrap_or(0);
        Self {
            key,
            relays: Relays::new(home),
            peers: BTreeMap::new(),
            last: None,
            nonces,
            base,
            next_tick: None,
            other_failures: 0,
            out: Vec::new(),
        }
    }

    /// Feeds one event at `now` and `wall` (UNIX ms); returns its actions (rules 1, 2).
    pub fn handle(&mut self, now: Duration, wall_ms: u64, event: Event<'_>) -> Step {
        let woke = self.woke(now, wall_ms);
        if woke {
            tracing::debug!("wake: every registration is suspect");
            self.network_changed(now, wall_ms);
        }
        let packet = match event {
            Event::Recv { from, bytes } => self.recv(now, wall_ms, from, bytes),
            Event::Tick => {
                self.tick(now, wall_ms);
                None
            }
            Event::NetworkChanged if woke => None,
            Event::NetworkChanged => {
                self.network_changed(now, wall_ms);
                None
            }
            Event::SendFailed { to, kind } => {
                self.send_failed(now, wall_ms, to, kind);
                None
            }
        };
        self.last = Some(Last { now, wall_ms });
        Step {
            actions: std::mem::take(&mut self.out),
            packet,
        }
    }

    /// Rule 9: the wall clock ran `WAKE_JUMP` ahead of `now` since the previous event.
    fn woke(&self, now: Duration, wall_ms: u64) -> bool {
        self.last.is_some_and(|last| {
            let mono = now.saturating_sub(last.now);
            let wall = Duration::from_millis(wall_ms.saturating_sub(last.wall_ms));
            wall.saturating_sub(mono) >= WAKE_JUMP
        })
    }

    fn split(
        &mut self,
        now: Duration,
        wall_ms: u64,
    ) -> (&mut Relays, &mut BTreeMap<NodeId, Peer>, Ctx<'_>) {
        let ctx = Ctx {
            now,
            wall_ms,
            key: &self.key,
            nonces: &mut self.nonces,
            base: self.base,
            out: &mut self.out,
        };
        (&mut self.relays, &mut self.peers, ctx)
    }

    /// Rules 3–7a: a relay datagram.
    fn recv(
        &mut self,
        now: Duration,
        wall_ms: u64,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<(NodeId, Range<usize>)> {
        let (relays, peers, mut ctx) = self.split(now, wall_ms);
        if relays.get(from).is_none() {
            // Raw peer control on a direct path; `Node` admits only known sources.
            let path = path::Path::new(from, true);
            peer::on_bytes(relays, peers, &mut ctx, (None, path), bytes);
            return None;
        }
        // Rule 3: only from a relay held or being registered at.
        let reg = relays.get_mut(from)?;
        let via = reg.addr;
        let event = reg.client.on_datagram(now, bytes)?;
        match event {
            ClientEvent::Packet { src, packet } => {
                let payload = bytes.get(packet.clone()).unwrap_or_default();
                let quic = peer::on_recv(relays, peers, &mut ctx, (src, via), payload);
                return quic.then_some((src, packet));
            }
            ClientEvent::Registered { observed } => {
                tracing::debug!(relay = %via, observed = %observed.addr(), "relay registered");
                // Rule 5: ping and poke its peers.
                peer::ping_now(relays, peers, &mut ctx, Some(via));
            }
            ClientEvent::RegisterDue
            | ClientEvent::IdLearned { .. }
            | ClientEvent::AddrChanged { .. } => {
                match event {
                    ClientEvent::IdLearned { relay_id } => {
                        tracing::info!(relay = %via, %relay_id, "relay id learned on first contact");
                    }
                    ClientEvent::AddrChanged { observed } => {
                        tracing::debug!(relay = %via, observed = %observed.addr(), "nat rebinding: re-registering");
                    }
                    _ => {}
                }
                // The client made a `REGISTER` due now (Relay rules 16, 22).
                reg.drive(&mut ctx);
            }
            // Rule 6: never a poke.
            ClientEvent::Pong => {}
            ClientEvent::Stopped(e) => {
                tracing::debug!(relay = %via, error = ?e, "relay registration stopped");
            }
        }
        None
    }

    /// Rules 8, 10–12: relay timers; on the ping tick, the peer pings.
    fn tick(&mut self, now: Duration, wall_ms: u64) {
        let due = self.next_tick.is_some_and(|t| now >= t);
        if due {
            self.next_tick = Some(now.saturating_add(TICK));
        }
        let (relays, peers, mut ctx) = self.split(now, wall_ms);
        for reg in relays.iter_mut() {
            reg.drive(&mut ctx);
        }
        if due {
            peer::tick(relays, peers, &mut ctx);
        }
    }

    /// Rules 13, 15, 16: every registration not stopped is suspect; then every path gets a
    /// `PEER_PING`. No path is marked dead.
    fn network_changed(&mut self, now: Duration, wall_ms: u64) {
        let (relays, peers, mut ctx) = self.split(now, wall_ms);
        for reg in relays.iter_mut() {
            reg.suspect(&mut ctx);
        }
        peer::ping_now(relays, peers, &mut ctx, None);
    }

    /// Rules 17–19: a send error is loss; `unreachable` makes a registration that is not
    /// retrying suspect. A lost `PEER_PING` counts as missed at the next tick.
    fn send_failed(&mut self, now: Duration, wall_ms: u64, to: SocketAddr, kind: FailKind) {
        if kind == FailKind::Other {
            self.other_failures = self.other_failures.saturating_add(1);
            tracing::debug!(%to, count = self.other_failures, "send failed: loss");
            return;
        }
        let (relays, _, mut ctx) = self.split(now, wall_ms);
        if let Some(reg) = relays.get_mut(to)
            && !reg.client.retrying()
        {
            reg.suspect(&mut ctx);
        }
    }

    /// The earliest instant `NetCore` needs a `Tick` (rule 12): a registration's timer, or
    /// the next ping tick while a peer is tracked. `None`: nothing is due.
    pub fn deadline(&self) -> Option<Duration> {
        let regs = self.relays.iter().filter_map(Reg::deadline);
        let tick = self.next_tick.filter(|_| !self.peers.is_empty());
        regs.chain(tick).min()
    }
}
