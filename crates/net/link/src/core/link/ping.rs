//! Peer pings as session records: path liveness, RTT, health and `Status`
//! (13-path-control.md, rules 1, 3, 5, 7–19; 16-link-handshake.md, rules 27, 36).
//!
//! Every `TICK`, each path of each held peer gets a `PING` sealed under the session we send
//! on. A `PONG` answers on the path its `PING` came by. Then `select` picks the path to send
//! on (rules 21–23), and a dead direct path that is not current goes (rule 35).

use super::origin::{Origin, Path};
use super::peers::Peer;
use super::select::{Seen, count_better, select};
use super::{LinkCore, LinkOutput, PeerAddr, Slot};
use lattice_key::NodeId;
use lattice_relay_proto::{LinkRecord, SessionIndex};
use lattice_transport::{LinkStatus, PathInfo, PathKind};
use std::net::SocketAddr;
use std::time::Duration;

/// Missed pings that kill a path (13-path-control.md, rule 10; proposed).
const MISSED_DEAD: u8 = 2;
/// An RTT move this large sends a `Status` (rule 15).
const RTT_STEP: Duration = Duration::from_millis(1);
/// A `PING` younger than this waits for the next tick (rule 13): `TICK / 2`.
const YOUNG: Duration = Duration::from_millis(500);

/// One path's ping state (rules 7–10).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PathPing {
    /// The last 3 RTT samples, newest first.
    rtts: [Option<Duration>; 3],
    missed: u8,
    /// The `t` of the last `PING` no `PONG` answered yet (rule 5).
    sent: Option<u64>,
    /// A sample came since the last tick (rule 22).
    fresh: bool,
    /// Consecutive better rounds (rule 22).
    better: u8,
}

impl PathPing {
    /// The minimum of the samples; no smoothing (rule 9).
    pub(super) fn rtt(&self) -> Option<Duration> {
        self.rtts.iter().flatten().min().copied()
    }

    /// At least 1 sample and fewer than [`MISSED_DEAD`] misses (rule 10).
    pub(super) fn alive(&self) -> bool {
        self.rtt().is_some() && !self.dead()
    }

    pub(super) fn dead(&self) -> bool {
        self.missed >= MISSED_DEAD
    }

    /// What `select` reads (rules 9, 10, 22).
    fn seen(&self) -> Seen {
        Seen {
            rtt: self.rtt(),
            dead: self.dead(),
            fresh: self.rtts.first().copied().flatten().filter(|_| self.fresh),
            better: self.better,
        }
    }

    /// A `PONG` answered the last `PING` after `rtt` (rule 8).
    pub(super) fn answered(&mut self, rtt: Duration) {
        self.rtts.rotate_right(1);
        if let Some(newest) = self.rtts.first_mut() {
            *newest = Some(rtt);
        }
        self.missed = 0;
        self.sent = None;
        self.fresh = true;
    }
}

/// What the last `Status` of a peer said (rule 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Shown {
    kind: PathKind,
    rtt: Duration,
    healthy: bool,
}

impl Shown {
    fn of(status: &LinkStatus) -> Self {
        Self {
            kind: status.path().kind(),
            rtt: status.path().rtt(),
            healthy: status.healthy(),
        }
    }

    fn moved(&self, now: &Self) -> bool {
        self.kind != now.kind
            || self.healthy != now.healthy
            || self.rtt.abs_diff(now.rtt) >= RTT_STEP
    }
}

/// Rules 7, 10, 13 at a tick: each path of `peer` whose last `PING` is old counts a miss; a
/// path that just died goes in `died`. Returns the paths due a `PING`: all but those with a
/// young one, which the next tick counts (rule 13).
fn count_misses(peer: &mut Peer, stamp: u64, died: &mut Vec<Path>) -> Vec<Path> {
    let paths = peer.paths.clone();
    peer.probes.retain(|p, _| paths.contains(p));
    let mut due = Vec::new();
    for path in paths {
        let ping = peer.probes.entry(path).or_default();
        let young = ping
            .sent
            .map(|t| Duration::from_micros(stamp.wrapping_sub(t)) < YOUNG);
        if young == Some(false) {
            ping.missed = ping.missed.saturating_add(1);
            if ping.missed == MISSED_DEAD {
                died.push(path);
            }
        }
        if young != Some(true) {
            due.push(path);
        }
    }
    due
}

/// The selector's list (rule 21): the relay paths first, then each direct path in the
/// order it appeared. `paths` is newest first.
fn ordered(paths: &[Path]) -> Vec<Path> {
    let relays = paths.iter().rev().filter(|p| matches!(p, Path::Relay(_)));
    let directs = paths.iter().rev().filter(|p| matches!(p, Path::Direct(_)));
    relays.chain(directs).copied().collect()
}

/// Rules 21–23 on `peer` at a tick, `current` its path to send on: the better count, then
/// `select`. Returns whether the path to send on changed.
fn reselect(peer: &mut Peer, current: Path) -> bool {
    let list = ordered(&peer.paths);
    let Some(at) = list.iter().position(|p| *p == current) else {
        return false;
    };
    let mut seen: Vec<Seen> = list
        .iter()
        .map(|p| peer.probes.get(p).map(PathPing::seen).unwrap_or_default())
        .collect();
    count_better(at, &mut seen);
    let pick = select(at, &seen);
    let switch = pick != at;
    for (path, s) in list.iter().zip(&seen) {
        let ping = peer.probes.entry(*path).or_default();
        ping.fresh = false;
        ping.better = if switch { 0 } else { s.better };
    }
    let to = list.get(pick).copied().unwrap_or(current);
    peer.current = Some(to);
    switch
}

impl LinkCore {
    /// The `t` of a `PING` sent now: the random base plus `now` in µs (rule 1).
    pub(super) fn stamp(&self, now: Duration) -> u64 {
        let us = u64::try_from(now.as_micros()).unwrap_or(u64::MAX);
        self.ping_base.wrapping_add(us)
    }

    /// The path we send on to `node` (rule 21): `select`'s pick while it is a path, else the
    /// send session's path, else the newest.
    pub(super) fn current_path(&self, node: &NodeId) -> Option<Path> {
        let p = self.peers.get(node)?;
        let session = || {
            p.sessions
                .iter()
                .rev()
                .find_map(|i| self.sending(i))
                .map(|s| s.path())
        };
        p.current
            .filter(|c| p.paths.contains(c))
            .or_else(session)
            .or_else(|| p.paths.first().copied())
    }

    /// The status of `peer`: the current path, its RTT while alive, and healthy while
    /// a session can send and some path is alive or new (rules 14, 16).
    pub fn status(&self, peer: PeerAddr) -> Option<LinkStatus> {
        let node = self.peers.node_at(peer)?;
        let p = self.peers.get(&node)?;
        let session = p.sessions.iter().any(|i| self.sending(i).is_some());
        let current = self.current_path(&node)?;
        let kind = match current {
            Path::Direct(_) => PathKind::Direct,
            Path::Relay(_) => PathKind::Relay,
        };
        let ping = p.probes.get(&current).copied().unwrap_or_default();
        let rtt = Some(ping).filter(PathPing::alive).and_then(|q| q.rtt());
        let live = p
            .paths
            .iter()
            .any(|q| !p.probes.get(q).is_some_and(PathPing::dead));
        Some(LinkStatus::new(
            PathInfo::new(kind, rtt.unwrap_or_default()),
            session && live,
        ))
    }

    /// A `Status` of `node` when its health, path or RTT moved, or to poke (rule 15).
    pub(super) fn report(&mut self, node: NodeId, poke: bool) {
        let Some(addr) = self.peers.get(&node).map(|p| p.addr) else {
            return;
        };
        let Some(status) = self.status(addr) else {
            return;
        };
        let now = Shown::of(&status);
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        if poke || peer.shown.is_none_or(|was| was.moved(&now)) {
            peer.shown = Some(now);
            self.outputs.push_back(LinkOutput::Status {
                peer: addr,
                status,
                poke,
            });
        }
    }

    /// Rule 7, every `TICK`, per held peer: count misses, the better count and `select`
    /// (rules 21–23), drop dead direct paths that are not current (rule 35), ping, report.
    /// A relay path that just died makes its registration suspect (rule 17); a direct one
    /// starts a punch round (rule 30). Unheld peers get no ping (16-link-handshake.md,
    /// rule 36).
    pub(super) fn ping_tick(&mut self, now: Duration) {
        let stamp = self.stamp(now);
        let nodes = self.pinged(now, |_| true);
        let mut died = Vec::new();
        for node in nodes {
            let current = self.current_path(&node);
            let Some(peer) = self.peers.get_mut(&node) else {
                continue;
            };
            let mut dead = Vec::new();
            let due = count_misses(peer, stamp, &mut dead);
            let switch = current.is_some_and(|c| reselect(peer, c));
            died.extend(dead.iter().filter_map(|p| match p {
                Path::Relay(relay) => Some(*relay),
                Path::Direct(_) => None,
            }));
            let gone = dead_directs(peer);
            for path in due.into_iter().filter(|p| !gone.contains(p)) {
                self.ping(now, node, path);
            }
            for path in &gone {
                self.peers.drop_path(node, *path);
            }
            if dead.iter().any(|p| matches!(p, Path::Direct(_))) {
                self.start_round(now, node);
            }
            self.report(node, switch);
        }
        for relay in died {
            tracing::debug!(%relay, "relay path dead: re-registering");
            self.regs.suspect_idle(now, relay);
        }
        self.resend_lists(now);
    }

    /// Rules 18 and 19: a `PING` now on every path of each held peer `routed` picks; with
    /// `poke`, each of them is poked too.
    pub(super) fn ping_now(&mut self, now: Duration, routed: impl Fn(&Peer) -> bool, poke: bool) {
        for node in self.pinged(now, routed) {
            let paths = self
                .peers
                .get(&node)
                .map(|p| p.paths.clone())
                .unwrap_or_default();
            for path in paths {
                self.ping(now, node, path);
            }
            if poke {
                self.report(node, true);
            }
        }
    }

    /// The held peers `routed` picks that have a session to send on.
    fn pinged(&self, now: Duration, routed: impl Fn(&Peer) -> bool) -> Vec<NodeId> {
        self.peers
            .iter()
            .filter(|(_, p)| p.held(now) && routed(p))
            .filter(|(n, _)| self.send_index(now, n).is_some())
            .map(|(n, _)| *n)
            .collect()
    }

    /// A `PING` to `node` on `path`, under the session we send on; it replaces the path's
    /// last one (rule 13). One that cannot go out counts as missed at the next tick.
    fn ping(&mut self, now: Duration, node: NodeId, path: Path) {
        let t = self.stamp(now);
        if let Some(p) = self.peers.get_mut(&node) {
            p.probes.entry(path).or_default().sent = Some(t);
        }
        let Some(index) = self.send_index(now, &node) else {
            return;
        };
        self.seal_to(index, path, LinkRecord::Ping(t));
    }

    /// Seals `record` under the session at `index` and sends it on `path`.
    pub(super) fn seal_to(&mut self, index: SessionIndex, path: Path, record: LinkRecord) {
        let Some(Slot::Session(s)) = self.slots.get_mut(&index) else {
            return;
        };
        let node = s.node();
        #[cfg(test)]
        self.sealed.push((node, record.clone()));
        if let Some(bytes) = s.seal(&record) {
            self.push(path, node, bytes);
        }
    }

    /// Rules 3, 4: a `PING` in the session at `index` gets its `PONG`, as long, on the
    /// path it came by: a relay path, a path or candidate of `node`, or a new address of a
    /// connected `node` (16-link-handshake.md, rule 37), which also gets one `PING` back.
    /// Only a sealed `PING` gets here, so only the peer itself triggers a `PING` back.
    pub(super) fn on_ping(
        &mut self,
        now: Duration,
        at: (SessionIndex, NodeId),
        origin: Origin,
        t: u64,
    ) {
        let (index, node) = at;
        let path = origin.path();
        let Path::Direct(addr) = path else {
            self.seal_to(index, path, LinkRecord::Pong(t));
            return;
        };
        // 13-path-control.md, rule 37: no `PONG` from a direct path while off.
        if self.direct_off() {
            return;
        }
        let Some(peer) = self.peers.get(&node) else {
            return;
        };
        let is_path = peer.paths.contains(&path);
        let known = is_path || peer.punch.is_candidate(addr);
        let connected = peer.connections > 0;
        if !known && !connected {
            return;
        }
        self.seal_to(index, path, LinkRecord::Pong(t));
        if !is_path && connected {
            self.ping_back(now, node, addr);
        }
    }

    /// Rules 5, 8, 15: a `PONG` counts only for the last `PING` on its path. The first one
    /// after every path was dead pokes. A `PONG` from an address that is not a path counts
    /// when it answers a raw `PING` of ours to it, and makes it a direct path
    /// (rule 31; 16-link-handshake.md, rule 37).
    pub(super) fn on_pong(&mut self, now: Duration, node: NodeId, origin: Origin, t: u64) {
        let stamp = self.stamp(now);
        let rtt = Duration::from_micros(stamp.wrapping_sub(t));
        let path = origin.path();
        // 13-path-control.md, rule 37: a direct `PONG` counts for nothing while off.
        if self.direct_off() && matches!(path, Path::Direct(_)) {
            return;
        }
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        let was_dead = peer
            .paths
            .iter()
            .all(|q| peer.probes.get(q).is_some_and(PathPing::dead));
        let made = !peer.paths.contains(&path);
        if made {
            let Path::Direct(addr) = path else {
                return;
            };
            if !peer.punch.answers(addr, t) {
                return;
            }
            peer.punch.made(addr);
            self.peers.join(node, path);
            tracing::debug!(%node, %addr, "direct path up");
        }
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        // 16-link-handshake.md, rule 37: the new address answered; the peer is there.
        let moved = peer.moving == Some((path, t)) && peer.paths.contains(&path);
        if moved {
            peer.moving = None;
            peer.current = Some(path);
        }
        let ping = peer.probes.entry(path).or_default();
        if ping.sent != Some(t) && !made && !moved {
            return;
        }
        ping.answered(rtt);
        let poke = (was_dead || moved) && peer.connections > 0;
        self.report(node, poke);
    }

    /// 16-link-handshake.md, rule 37: `node` handshook from the new direct `path`. A `PING`
    /// goes there now; its exact `t` back in a sealed `PONG` from `path` makes it current.
    pub(super) fn validate(&mut self, now: Duration, node: NodeId, path: Path) {
        let t = self.stamp(now);
        if let Some(peer) = self.peers.get_mut(&node) {
            peer.moving = Some((path, t));
        }
        self.ping(now, node, path);
    }

    /// Rule 19 after a `REG_OK` at `relay`: the held peers routed through it are pinged and
    /// poked now.
    pub(super) fn ping_routed(&mut self, now: Duration, relay: SocketAddr) {
        let path = Path::relay(relay);
        self.ping_now(now, |p| p.paths.contains(&path), true);
    }
}

/// Rule 35: `peer`'s dead direct paths other than its current one, to drop.
fn dead_directs(peer: &Peer) -> Vec<Path> {
    peer.paths
        .iter()
        .copied()
        .filter(|p| matches!(p, Path::Direct(_)) && Some(*p) != peer.current)
        .filter(|p| peer.probes.get(p).is_some_and(PathPing::dead))
        .collect()
}
