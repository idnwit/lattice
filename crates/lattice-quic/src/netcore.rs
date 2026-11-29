//! `NetCore`: the sans-IO connection core of a node (10-netcore.md; D55).
//!
//! It owns the relay registrations (home plus each dialed peer's relay), the route of every
//! peer, the suspect and rebind rounds with their one retry timer, the stall check and its
//! probes, and wake detection. `Node` is its only caller ([`crate::node`], D56): four events
//! in, two actions out, one event at a time through `&mut self`.
//!
//! No I/O and no clock: every event carries `now` (monotonic, since the node started) and
//! `wall` (UNIX ms). Nonces come from an injected source: the OS CSPRNG in production, a
//! seed in tests (.rules/verification.md, rule 2).

mod config;
#[cfg(test)]
mod inspect;
mod nonce;
mod relays;
mod round;
mod stall;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_props;
#[cfg(test)]
mod tests_relays;
#[cfg(test)]
mod tests_round;
#[cfg(test)]
mod tests_scenarios;
#[cfg(test)]
mod tests_stall;

use lattice_key::{NodeId, NodeKey};
use lattice_relay_proto::ClientEvent;
use lattice_transport::HomeRelay;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

pub(crate) use nonce::Nonces;
pub(crate) use relays::{Ready, same_endpoint};
use relays::{Reg, Relays};
use stall::Peer;

/// Silence with unanswered ack-eliciting sends that stalls a peer (rule 10; proposed).
pub(crate) const STALL_SILENCE: Duration = Duration::from_secs(3);
/// Silence that stalls an idle peer: two missed QUIC keep-alives (rule 10; proposed).
pub(crate) const STALL_IDLE: Duration = Duration::from_secs(10);
/// Gap between stall probes (rule 11; proposed).
pub(crate) const STALL_PROBE: Duration = Duration::from_secs(1);
/// Unanswered stall probes that open a suspect round (rule 11; proposed).
pub(crate) const PROBE_LOSS: u8 = 2;
/// First retry wait of an open round; doubles per unanswered retry up to
/// `REGISTER_RETRY` (rules 13, 14; proposed).
pub(crate) const REGISTER_FAST: Duration = Duration::from_secs(1);
/// A clock jump this large is a wake (rule 9; proposed).
pub(crate) const WAKE_JUMP: Duration = Duration::from_secs(5);

/// Peers `NetCore` tracks at most, like the virtual addresses (01-transport.md, Paths
/// rule 9): a `RECV` can name any NodeId.
const MAX_PEERS: usize = crate::vaddr::MAX_PEERS;

/// The kind of a UDP send error (10-netcore.md › Events in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailKind {
    /// `ENETUNREACH`, `EHOSTUNREACH`, `EADDRNOTAVAIL`, `ENETDOWN`: the interface is gone.
    Unreachable,
    /// Anything else, for example `ENOBUFS`.
    Other,
}

impl FailKind {
    /// The kind of an I/O error.
    pub(crate) fn of(kind: std::io::ErrorKind) -> Self {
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
pub(crate) enum Event<'a> {
    /// A datagram the node read whose first byte names a relay message.
    Recv { from: SocketAddr, bytes: &'a [u8] },
    /// The deadline passed, or a first ack-eliciting send; `sent`: the peers sent an
    /// ack-eliciting packet since the previous `Tick`.
    Tick { sent: &'a [NodeId] },
    /// An OS path change or a wake, from the host.
    NetworkChanged,
    /// A UDP send failed, other than `WouldBlock`.
    SendFailed { to: SocketAddr, kind: FailKind },
}

/// A peer's link as `NetCore` sees it (10-netcore.md › Actions out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    pub(crate) peer: NodeId,
    /// The relay the route goes through: the path is `(relay, via)`.
    pub(crate) via: SocketAddr,
    pub(crate) healthy: bool,
    /// Ping each connection to `peer` (12-node.md, rule 13).
    pub(crate) poke: bool,
}

/// One action out, executed in order (rule 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    /// One UDP send.
    Send { to: SocketAddr, bytes: Vec<u8> },
    /// New route or health of a peer.
    Status(Status),
}

/// What one event gave.
#[derive(Debug, Default)]
pub(crate) struct Step {
    pub(crate) actions: Vec<Action>,
    /// A `RECV`: the QUIC packet from `src` at this range of the datagram.
    pub(crate) packet: Option<(NodeId, Range<usize>)>,
}

/// The clock of the previous event, for wake detection (rule 9).
#[derive(Debug, Clone, Copy)]
struct Last {
    now: Duration,
    wall_ms: u64,
    deadline: Option<Duration>,
}

/// The sans-IO connection core of one node (10-netcore.md › State).
pub(crate) struct NetCore {
    key: Arc<NodeKey>,
    relays: Relays,
    peers: BTreeMap<NodeId, Peer>,
    last: Option<Last>,
    nonces: Nonces,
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
    out: &'a mut Vec<Action>,
}

impl NetCore {
    /// A core registering at `home` (none in direct-only mode), signing with `key`.
    pub(crate) fn new(key: Arc<NodeKey>, home: Option<HomeRelay>, nonces: Nonces) -> Self {
        Self {
            key,
            relays: Relays::new(home),
            peers: BTreeMap::new(),
            last: None,
            nonces,
            other_failures: 0,
            out: Vec::new(),
        }
    }

    /// Feeds one event at `now` and `wall` (UNIX ms); returns its actions (rules 1, 2).
    pub(crate) fn handle(&mut self, now: Duration, wall_ms: u64, event: Event<'_>) -> Step {
        let woke = self.woke(now, wall_ms, matches!(event, Event::Tick { .. }));
        if woke {
            tracing::debug!("wake: every registration is suspect");
            self.network_changed(now, wall_ms);
        }
        let packet = match event {
            Event::Recv { from, bytes } => self.recv(now, wall_ms, from, bytes),
            Event::Tick { sent } => {
                self.tick(now, wall_ms, sent);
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
        self.last = Some(Last {
            now,
            wall_ms,
            deadline: self.deadline(),
        });
        Step {
            actions: std::mem::take(&mut self.out),
            packet,
        }
    }

    /// Rule 9: the wall clock ran `WAKE_JUMP` ahead of `now` since the previous event, or
    /// a `Tick` came `WAKE_JUMP` after its deadline.
    fn woke(&self, now: Duration, wall_ms: u64, tick: bool) -> bool {
        let Some(last) = self.last else {
            return false;
        };
        let mono = now.saturating_sub(last.now);
        let wall = Duration::from_millis(wall_ms.saturating_sub(last.wall_ms));
        let jumped = wall.saturating_sub(mono) >= WAKE_JUMP;
        // A deadline before the previous event was due at it.
        let late = tick
            && last
                .deadline
                .is_some_and(|d| now >= d.max(last.now).saturating_add(WAKE_JUMP));
        jumped || late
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
            out: &mut self.out,
        };
        (&mut self.relays, &mut self.peers, ctx)
    }

    /// Rules 3–7: a relay datagram.
    fn recv(
        &mut self,
        now: Duration,
        wall_ms: u64,
        from: SocketAddr,
        bytes: &[u8],
    ) -> Option<(NodeId, Range<usize>)> {
        let (relays, peers, mut ctx) = self.split(now, wall_ms);
        // Rule 3: only from a relay held or being registered at.
        let reg = relays.get_mut(from)?;
        let event = reg.client.on_datagram(now, bytes)?;
        match event {
            ClientEvent::Packet { src, packet } => {
                stall::on_recv(peers, &mut ctx, src, reg.addr);
                return Some((src, packet));
            }
            ClientEvent::Registered { observed } => {
                tracing::debug!(relay = %reg.addr, observed = %observed.addr(), "relay registered");
                reg.probe = None;
                if reg.round.take().is_some() {
                    // Rule 5: the round ended; the relay path works again.
                    stall::poke_via(peers, &mut ctx, reg.addr);
                }
            }
            ClientEvent::RegisterDue | ClientEvent::IdLearned { .. } => {
                if let ClientEvent::IdLearned { relay_id } = event {
                    tracing::info!(relay = %reg.addr, %relay_id, "relay id pinned on first contact");
                }
                round::answered(reg, &mut ctx);
            }
            ClientEvent::AddrChanged { observed } => {
                tracing::debug!(relay = %reg.addr, observed = %observed.addr(), "nat rebinding: re-registering");
                reg.probe = None;
                if reg.round.is_none() {
                    round::open(reg, &mut ctx, relays::RoundKind::Rebind);
                }
            }
            ClientEvent::Pong => {
                // Rule 6: the first PONG in a stall ends its probes and pokes.
                if reg.probe.take().is_some() {
                    stall::poke_via(peers, &mut ctx, reg.addr);
                }
            }
            ClientEvent::Stopped(e) => {
                tracing::debug!(relay = %reg.addr, error = ?e, "relay registration stopped");
                reg.round = None;
                reg.probe = None;
            }
            // Hole punching lands in M2.5.
            ClientEvent::PunchGo { .. } => {}
        }
        None
    }

    /// Rules 8, 10–12: timers, rounds, probes, the stall check.
    fn tick(&mut self, now: Duration, wall_ms: u64, sent: &[NodeId]) {
        let (relays, peers, mut ctx) = self.split(now, wall_ms);
        for peer in sent {
            if let Some(p) = peers.get_mut(peer) {
                p.unanswered_since.get_or_insert(now);
            }
        }
        for reg in relays.iter_mut() {
            round::drive(reg, &mut ctx);
            stall::drive_probe(reg, &mut ctx);
        }
        stall::check(relays, peers, &mut ctx);
    }

    /// Rules 13, 15, 16: every registration not stopped opens a suspect round, unless
    /// coalesced.
    fn network_changed(&mut self, now: Duration, wall_ms: u64) {
        let (relays, _, mut ctx) = self.split(now, wall_ms);
        for reg in relays.iter_mut() {
            round::network_changed(reg, &mut ctx);
        }
    }

    /// Rules 17–19: a send error is loss; `unreachable` may open one round.
    fn send_failed(&mut self, now: Duration, wall_ms: u64, to: SocketAddr, kind: FailKind) {
        if kind == FailKind::Other {
            self.other_failures = self.other_failures.saturating_add(1);
            tracing::debug!(%to, count = self.other_failures, "send failed: loss");
            return;
        }
        let (relays, _, mut ctx) = self.split(now, wall_ms);
        if let Some(reg) = relays.get_mut(to) {
            round::send_failed(reg, &mut ctx);
        }
    }

    /// The earliest instant `NetCore` needs a `Tick` (rule 12). `None`: nothing is due.
    pub(crate) fn deadline(&self) -> Option<Duration> {
        let regs = self.relays.iter().filter_map(Reg::deadline);
        let peers = self.peers.values().filter_map(Peer::deadline);
        regs.chain(peers).min()
    }

    /// Config calls change the deadline at a time `NetCore` does not know: until the next
    /// event, no `Tick` counts as late (rule 9). The wall clock check still holds.
    fn refresh(&mut self) {
        if let Some(last) = &mut self.last {
            last.deadline = None;
        }
    }
}
