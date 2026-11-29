//! Peers, routes and the stall check (10-netcore.md, rules 6, 7, 10, 11).

use super::relays::{Reg, Relays, RoundKind, same_endpoint};
use super::{Action, Ctx, MAX_PEERS, PROBE_LOSS, STALL_IDLE, STALL_PROBE, STALL_SILENCE, Status};
use super::{relays::Probe, round};
use lattice_key::NodeId;
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::time::Duration;

/// One peer: its route and its health (10-netcore.md › State).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Peer {
    /// The relay of its route.
    pub(super) via: SocketAddr,
    pub(super) last_rx: Duration,
    /// The first ack-eliciting send to it no packet answered yet.
    pub(super) unanswered_since: Option<Duration>,
    pub(super) healthy: bool,
}

impl Peer {
    pub(super) fn new(via: SocketAddr, now: Duration) -> Self {
        Self {
            via,
            last_rx: now,
            unanswered_since: None,
            healthy: true,
        }
    }

    /// When a healthy peer stalls unless a packet comes (rules 10, 12).
    pub(super) fn deadline(&self) -> Option<Duration> {
        if !self.healthy {
            return None;
        }
        let idle = self.last_rx.saturating_add(STALL_IDLE);
        let silent = self
            .unanswered_since
            .map(|u| u.saturating_add(STALL_SILENCE));
        Some(silent.map_or(idle, |s| s.min(idle)))
    }

    fn status(&self, peer: NodeId, poke: bool) -> Action {
        Action::Status(Status {
            peer,
            via: self.via,
            healthy: self.healthy,
            poke,
        })
    }
}

/// Rule 7: a `RECV` from `src` through the relay at `via`.
pub(super) fn on_recv(
    peers: &mut BTreeMap<NodeId, Peer>,
    ctx: &mut Ctx<'_>,
    src: NodeId,
    via: SocketAddr,
) {
    if !peers.contains_key(&src) && peers.len() >= MAX_PEERS {
        return;
    }
    let mut changed = false;
    let p = peers.entry(src).or_insert_with(|| {
        changed = true;
        Peer::new(via, ctx.now)
    });
    changed |= !same_endpoint(p.via, via);
    p.via = via;
    p.last_rx = ctx.now;
    p.unanswered_since = None;
    if !p.healthy {
        p.healthy = true;
        ctx.out.push(p.status(src, true));
    } else if changed {
        ctx.out.push(p.status(src, false));
    }
}

/// Rules 5 and 6: `Status{poke: true}` to every peer routed through `via`.
pub(super) fn poke_via(peers: &BTreeMap<NodeId, Peer>, ctx: &mut Ctx<'_>, via: SocketAddr) {
    for (id, p) in peers {
        if same_endpoint(p.via, via) {
            ctx.out.push(p.status(*id, true));
        }
    }
}

/// Rule 11: the next stall probe, or a suspect round after `PROBE_LOSS` lost ones.
pub(super) fn drive_probe(reg: &mut Reg, ctx: &mut Ctx<'_>) {
    let Some(probe) = reg.probe else {
        return;
    };
    if ctx.now < probe.next {
        return;
    }
    if probe.sent >= PROBE_LOSS {
        reg.probe = None;
        tracing::debug!(relay = %reg.addr, "stall probes lost: re-registering");
        if reg.round.is_none() {
            round::open(reg, ctx, RoundKind::Suspect);
        }
        return;
    }
    send_probe(reg, ctx, probe.sent.saturating_add(1));
}

/// One `KEEPALIVE` probe. Without a token none can go out: it counts as lost.
fn send_probe(reg: &mut Reg, ctx: &mut Ctx<'_>, sent: u8) {
    let mut bytes = Vec::new();
    if reg.client.keepalive_now(ctx.now, &mut bytes) {
        ctx.out.push(Action::Send {
            to: reg.addr,
            bytes,
        });
    }
    reg.probe = Some(Probe {
        sent,
        next: ctx.now.saturating_add(STALL_PROBE),
    });
}

/// Rule 10: a healthy peer stalls on silence with unanswered sends, or on idleness. A
/// stall reports it and probes its route at once.
pub(super) fn check(relays: &mut Relays, peers: &mut BTreeMap<NodeId, Peer>, ctx: &mut Ctx<'_>) {
    for (id, p) in peers.iter_mut() {
        if !p.healthy || p.deadline().is_none_or(|d| ctx.now < d) {
            continue;
        }
        p.healthy = false;
        tracing::debug!(peer = ?id, "peer stalled");
        ctx.out.push(p.status(*id, false));
        if let Some(reg) = relays.get_mut(p.via)
            && reg.probe.is_none()
            && reg.client.stopped().is_none()
        {
            send_probe(reg, ctx, 1);
        }
    }
}
