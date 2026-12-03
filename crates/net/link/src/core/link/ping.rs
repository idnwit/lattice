//! Peer pings as session records: path liveness, RTT, health and `Status`
//! (13-path-control.md, rules 1, 3, 5, 7–19; 16-link-handshake.md, rules 27, 36).
//!
//! Every `TICK`, each path of each held peer gets a `PING` sealed under the session we send
//! on. A `PONG` answers on the path its `PING` came by. The selector, candidates and punch
//! rounds come with D64 step 7: the current path is the send session's (rule 21).

use super::origin::{Origin, Path};
use super::peers::Peer;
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
}

impl PathPing {
    /// The minimum of the samples; no smoothing (rule 9).
    fn rtt(&self) -> Option<Duration> {
        self.rtts.iter().flatten().min().copied()
    }

    /// At least 1 sample and fewer than [`MISSED_DEAD`] misses (rule 10).
    fn alive(&self) -> bool {
        self.rtt().is_some() && !self.dead()
    }

    fn dead(&self) -> bool {
        self.missed >= MISSED_DEAD
    }

    /// A `PONG` answered the last `PING` after `rtt` (rule 8).
    fn answered(&mut self, rtt: Duration) {
        self.rtts.rotate_right(1);
        if let Some(newest) = self.rtts.first_mut() {
            *newest = Some(rtt);
        }
        self.missed = 0;
        self.sent = None;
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
/// relay path that just died goes in `died`. Returns the paths due a `PING`: all but those
/// with a young one, which the next tick counts (rule 13).
fn count_misses(peer: &mut Peer, stamp: u64, died: &mut Vec<SocketAddr>) -> Vec<Path> {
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
            if let (MISSED_DEAD, Path::Relay(relay)) = (ping.missed, path) {
                died.push(relay);
            }
        }
        if young != Some(true) {
            due.push(path);
        }
    }
    due
}

impl LinkCore {
    /// The `t` of a `PING` sent now: the random base plus `now` in µs (rule 1).
    fn stamp(&self, now: Duration) -> u64 {
        let us = u64::try_from(now.as_micros()).unwrap_or(u64::MAX);
        self.ping_base.wrapping_add(us)
    }

    /// The status of `peer`: the send session's path, its RTT while alive, and healthy while
    /// a session can send and some path is alive or new (rules 14, 16).
    pub fn status(&self, peer: PeerAddr) -> Option<LinkStatus> {
        let node = self.peers.node_at(peer)?;
        let p = self.peers.get(&node)?;
        let path = p
            .sessions
            .iter()
            .rev()
            .find_map(|i| self.sending(i))
            .map(|s| s.path());
        let current = path.or_else(|| p.paths.first().copied())?;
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
            path.is_some() && live,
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

    /// Rule 7, every `TICK`: per path of each held peer, count a miss, ping, report. A
    /// relay path that just died makes its registration suspect (rule 17). Unheld peers get
    /// no ping (16-link-handshake.md, rule 36).
    pub(super) fn ping_tick(&mut self, now: Duration) {
        let stamp = self.stamp(now);
        let nodes = self.pinged(now, |_| true);
        let mut died = Vec::new();
        for node in nodes {
            let Some(peer) = self.peers.get_mut(&node) else {
                continue;
            };
            let due = count_misses(peer, stamp, &mut died);
            for path in due {
                self.ping(now, node, path);
            }
            self.report(node, false);
        }
        for relay in died {
            tracing::debug!(%relay, "relay path dead: re-registering");
            self.regs.suspect_idle(now, relay);
        }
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
    fn seal_to(&mut self, index: SessionIndex, path: Path, record: LinkRecord) {
        let Some(Slot::Session(s)) = self.slots.get_mut(&index) else {
            return;
        };
        let node = s.node();
        if let Some(bytes) = s.seal(&record) {
            self.push(path, node, bytes);
        }
    }

    /// Rules 3, 4: a `PING` in the session at `index` gets its `PONG`, as long, on the
    /// path it came by.
    pub(super) fn on_ping(&mut self, index: SessionIndex, origin: Origin, t: u64) {
        self.seal_to(index, origin.path(), LinkRecord::Pong(t));
    }

    /// Rules 5, 8, 15: a `PONG` counts only for the last `PING` on its path. The first one
    /// after every path was dead pokes.
    pub(super) fn on_pong(&mut self, now: Duration, node: NodeId, origin: Origin, t: u64) {
        let stamp = self.stamp(now);
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        let was_dead = peer
            .paths
            .iter()
            .all(|q| peer.probes.get(q).is_some_and(PathPing::dead));
        let Some(ping) = peer
            .probes
            .get_mut(&origin.path())
            .filter(|p| p.sent == Some(t))
        else {
            return;
        };
        ping.answered(Duration::from_micros(stamp.wrapping_sub(t)));
        let poke = was_dead && peer.connections > 0;
        self.report(node, poke);
    }

    /// Rule 19 after a `REG_OK` at `relay`: the held peers routed through it are pinged and
    /// poked now.
    pub(super) fn ping_routed(&mut self, now: Duration, relay: SocketAddr) {
        let path = Path::relay(relay);
        self.ping_now(now, |p| p.paths.contains(&path), true);
    }
}
