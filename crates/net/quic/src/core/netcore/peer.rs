//! Peers: their paths, the peer ping and health (13-path-control.md; 10-netcore.md,
//! rules 5, 7, 7a, 10, 11, 13, 18; D58).

use super::path::{MISSED_DEAD, Path, count_better, select};
use super::relays::{Relays, RoundKind};
use super::{Action, Ctx, Status, TICK, round};
use crate::msg::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::{Datagram, PeerMsg, classify};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

/// An RTT move this large sends a `Status` (13-path-control.md, rule 15).
const RTT_STEP: Duration = Duration::from_millis(1);

/// What the last `Status` said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shown {
    via: SocketAddr,
    rtt: Duration,
    healthy: bool,
}

/// One peer: its paths, the selected one, and what `Node` was told (10-netcore.md › State).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Peer {
    pub(super) paths: Vec<Path>,
    pub(super) current: usize,
    shown: Shown,
}

impl Peer {
    /// A peer with one new path through `via`, relay or `direct`: healthy, no RTT yet.
    pub(super) fn new(via: SocketAddr, direct: bool) -> Self {
        let shown = Shown {
            via,
            rtt: Duration::ZERO,
            healthy: true,
        };
        Self {
            paths: vec![Path::new(via, direct)],
            current: 0,
            shown,
        }
    }

    /// Some path is alive or new (rule 14).
    pub(super) fn healthy(&self) -> bool {
        self.paths.iter().any(|p| !p.dead())
    }

    /// The current path; a peer always has one.
    pub(super) fn path(&self) -> Option<&Path> {
        self.paths.get(self.current)
    }

    pub(super) fn status(&self, peer: NodeId, poke: bool) -> Status {
        let path = self.path();
        Status {
            peer,
            via: path.map_or(self.shown.via, |p| p.via),
            rtt: path
                .filter(|p| p.alive())
                .and_then(Path::rtt)
                .unwrap_or_default(),
            healthy: self.healthy(),
            poke,
        }
    }

    /// Moves the current relay path to the relay at `via` (10-netcore.md, rule 7). Its
    /// samples and its pending `PEER_PING` stay: an unanswered one is still missed.
    pub(super) fn reroute(&mut self, via: SocketAddr) {
        if let Some(p) = self.paths.get_mut(self.current)
            && !p.direct
            && !same_endpoint(p.via, via)
        {
            p.via = via;
        }
    }

    /// Rules 21–23 and 15: selects, then says what changed. A switch resets every `better`
    /// and pokes.
    fn reselect(&mut self, peer: NodeId, out: &mut Vec<Action>, poke: bool) {
        let next = select(self.current, &self.paths);
        let switched = next != self.current;
        if switched {
            self.current = next;
            for p in &mut self.paths {
                p.better = 0;
            }
        }
        self.report(peer, out, poke || switched);
    }

    /// A `Status` when health, path or RTT moved, or to poke (rule 15).
    pub(super) fn report(&mut self, peer: NodeId, out: &mut Vec<Action>, poke: bool) {
        let s = self.status(peer, poke);
        let moved = !same_endpoint(s.via, self.shown.via)
            || s.healthy != self.shown.healthy
            || s.rtt.abs_diff(self.shown.rtt) >= RTT_STEP;
        if moved || poke {
            self.shown = Shown {
                via: s.via,
                rtt: s.rtt,
                healthy: s.healthy,
            };
            out.push(Action::Status(s));
        }
    }
}

/// The `t` of a `PEER_PING` sent now: the random base plus `now` in µs (rule 1).
fn stamp(ctx: &Ctx<'_>) -> u64 {
    let us = u64::try_from(ctx.now.as_micros()).unwrap_or(u64::MAX);
    ctx.base.wrapping_add(us)
}

/// Sends `msg` to `peer` on `path`: raw to a direct one, else through its relay while it
/// holds a token (rule 2).
fn send(relays: &Relays, ctx: &mut Ctx<'_>, peer: NodeId, path: &Path, msg: PeerMsg) {
    if path.direct {
        return raw(ctx, path.via, msg);
    }
    let Some(reg) = relays.get(path.via) else {
        return;
    };
    let mut bytes = Vec::new();
    if reg
        .client
        .wrap_send(peer, &msg.encode(), &mut bytes)
        .is_some()
    {
        ctx.out.push(Action::Send {
            to: reg.addr,
            bytes,
        });
    }
}

/// `msg` raw in one UDP datagram to `to`: a direct path.
fn raw(ctx: &mut Ctx<'_>, to: SocketAddr, msg: PeerMsg) {
    let bytes = msg.encode().to_vec();
    ctx.out.push(Action::Send { to, bytes });
}

/// A `PEER_PING` on `path`; it replaces the last one (rule 13). One that cannot go out
/// counts as missed at the next tick.
fn ping(path: &mut Path, relays: &Relays, ctx: &mut Ctx<'_>, peer: NodeId) {
    let t = stamp(ctx);
    path.sent = Some(t);
    send(relays, ctx, peer, path, PeerMsg::Ping(t));
}

/// Rule 11: a relay path that just died opens a suspect round on its registration, unless
/// one is open: then its `SendFailed` already counted (rule 18).
fn died(relays: &mut Relays, ctx: &mut Ctx<'_>, via: SocketAddr) {
    if let Some(reg) = relays.get_mut(via)
        && reg.round.is_none()
    {
        tracing::debug!(relay = %reg.addr, "relay path dead: re-registering");
        round::open(reg, ctx, RoundKind::Suspect);
    }
}

/// Rule 10, every `TICK`: count misses, ping every path, count better rounds, select.
pub(super) fn tick(relays: &mut Relays, peers: &mut BTreeMap<NodeId, Peer>, ctx: &mut Ctx<'_>) {
    for (id, p) in peers.iter_mut() {
        for path in &mut p.paths {
            if let Some(t) = path.sent {
                if Duration::from_micros(stamp(ctx).wrapping_sub(t)) < TICK / 2 {
                    // Sent between ticks (rules 13, 18, 19): the next tick counts it.
                    continue;
                }
                path.missed = path.missed.saturating_add(1);
                if path.missed == MISSED_DEAD {
                    died(relays, ctx, path.via);
                }
            }
            ping(path, relays, ctx, *id);
        }
        count_better(p.current, &mut p.paths);
        p.reselect(*id, ctx.out, false);
    }
}

/// Rules 13 and 18 (every path of every peer), or rule 5 (the paths through `via`): a
/// `PEER_PING` now. Rule 5 also pokes those peers.
pub(super) fn ping_now(
    relays: &Relays,
    peers: &mut BTreeMap<NodeId, Peer>,
    ctx: &mut Ctx<'_>,
    via: Option<SocketAddr>,
) {
    for (id, p) in peers.iter_mut() {
        let mut through = false;
        for path in &mut p.paths {
            if via.is_none_or(|v| same_endpoint(v, path.via)) {
                ping(path, relays, ctx, *id);
                through = true;
            }
        }
        if through && via.is_some() {
            p.report(*id, ctx.out, true);
        }
    }
}

/// A `RECV` payload from `src` through the relay at `via`: peer control (rule 7a), or QUIC
/// that moves the route and nothing else (rule 7). True for QUIC.
pub(super) fn on_recv(
    relays: &Relays,
    peers: &mut BTreeMap<NodeId, Peer>,
    ctx: &mut Ctx<'_>,
    (src, via): (NodeId, SocketAddr),
    payload: &[u8],
) -> bool {
    if on_bytes(
        relays,
        peers,
        ctx,
        (Some(src), Path::new(via, false)),
        payload,
    ) {
        return false;
    }
    if let Some(p) = peers.get_mut(&src) {
        p.reroute(via);
        p.report(src, ctx.out, false);
    }
    true
}

/// Rule 7a: `bytes` from `src` on `path` that are peer control go to [`control`]; unknown
/// peer control is dropped. Returns false for anything else: QUIC.
pub(super) fn on_bytes(
    relays: &Relays,
    peers: &mut BTreeMap<NodeId, Peer>,
    ctx: &mut Ctx<'_>,
    from: (Option<NodeId>, Path),
    bytes: &[u8],
) -> bool {
    if classify(bytes) != Datagram::Peer {
        return false;
    }
    if let Some(msg) = PeerMsg::decode(bytes) {
        control(relays, peers, ctx, from, msg);
    }
    true
}

/// Rule 7a: a peer control message from `src` on `path`. A `PEER_PING` gets its
/// `PEER_PONG` on the same path, from any peer; a `PEER_PONG` counts only for the last
/// `PEER_PING` on that path (rules 3, 5, 8). The first after all paths were dead pokes.
pub(super) fn control(
    relays: &Relays,
    peers: &mut BTreeMap<NodeId, Peer>,
    ctx: &mut Ctx<'_>,
    (src, path): (Option<NodeId>, Path),
    msg: PeerMsg,
) {
    let t = match msg {
        PeerMsg::Ping(t) => {
            return match src {
                Some(id) if !path.direct => send(relays, ctx, id, &path, PeerMsg::Pong(t)),
                _ => raw(ctx, path.via, PeerMsg::Pong(t)),
            };
        }
        PeerMsg::Pong(t) => t,
    };
    let via = path.via;
    // A direct `PEER_PONG` names no peer: its address does.
    let src = src.or_else(|| {
        let at = |p: &Peer| {
            p.paths
                .iter()
                .any(|x| x.direct && same_endpoint(x.via, via))
        };
        peers.iter().find(|(_, p)| at(p)).map(|(id, _)| *id)
    });
    let Some(src) = src else {
        return;
    };
    let Some(p) = peers.get_mut(&src) else {
        return;
    };
    let was = p.healthy();
    let rtt = stamp(ctx).wrapping_sub(t);
    let Some(path) = p
        .paths
        .iter_mut()
        .find(|x| same_endpoint(x.via, via) && x.sent == Some(t))
    else {
        return;
    };
    path.answered(Duration::from_micros(rtt));
    p.reselect(src, ctx.out, !was);
}
