//! Link peers: one per NodeId with a confirmed session, their `PeerAddr`s, holds, grace and
//! eviction, and the trusted set (16-link-handshake.md, rules 5, 14, 31–36).

use super::noise::Hello;
use super::origin::{Path, Source};
use super::ping::{PathPing, Shown};
use super::punch::Punch;
use super::{MAX_TRUSTED, PeerAddr};
use crate::core::MAX_PEERS;
use lattice_key::{NodeId, NodeKey, TagKey};
use lattice_relay_proto::SessionIndex;
use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::time::Duration;

/// How long a new peer is held after its first session (rule 33).
pub(super) const PEER_GRACE: Duration = Duration::from_secs(5);
/// Untrusted peers in grace per source and node-wide (rule 33).
const GRACE_PER_SOURCE: usize = 16;
const GRACE_NODE: usize = 256;
/// Unheld peers at most (rule 34).
const MAX_UNHELD: usize = 1_024;
/// Relay paths one peer keeps, newest first (rule 37).
const MAX_RELAY_PATHS: usize = 4;
/// Direct paths one peer keeps, newest first, apart from its relay paths, so a direct path
/// never pushes a relay path out (rule 37; proposed).
pub(super) const MAX_DIRECT_PATHS: usize = 3;
/// Trusted peers a `tag` is checked against on a direct path (rule 14).
pub(super) const TAG_CANDIDATES: usize = 4;

/// One link peer (rule 31).
#[derive(Debug)]
pub(super) struct Peer {
    pub(super) addr: PeerAddr,
    pub(super) statik: [u8; 32],
    /// Our indexes of its confirmed sessions, oldest first.
    pub(super) sessions: Vec<SessionIndex>,
    pub(super) paths: Vec<Path>,
    /// QUIC connections on it (`hold`, `release`).
    pub(super) connections: u32,
    /// Held by a local dial until then (rule 33).
    pub(super) dial_until: Option<Duration>,
    pub(super) grace_until: Option<Duration>,
    pub(super) source: Source,
    pub(super) active: Duration,
    /// The newest confirmed `INIT` payload from it (rule 18).
    pub(super) hello: Option<Hello>,
    /// When we last sent it an `INIT` (rule 23).
    pub(super) last_init: Option<Duration>,
    /// Each path's pings (13-path-control.md, rules 7–10).
    pub(super) probes: BTreeMap<Path, PathPing>,
    /// What its last `Status` said (13-path-control.md, rule 15).
    pub(super) shown: Option<Shown>,
    /// The path we send on, `select`'s pick (13-path-control.md, rule 21).
    pub(super) current: Option<Path>,
    /// Its candidates and punch rounds (13-path-control.md, rules 28–35).
    pub(super) punch: Punch,
    /// The direct path our last re-handshake sent an `INIT` on beside the relay, until a
    /// session confirms (rule 23).
    pub(super) init_on: Option<Path>,
    /// A new direct address a handshake came from, and the `t` of our `PING` to it: its
    /// sealed `PONG` makes it current (rule 37).
    pub(super) moving: Option<(Path, u64)>,
}

impl Peer {
    /// Rule 33: connected, dialed, or in grace.
    pub(super) fn held(&self, now: Duration) -> bool {
        self.connections > 0
            || self.dial_until.is_some_and(|t| now < t)
            || self.grace_until.is_some_and(|t| now < t)
    }

    /// Adds `path` as the newest (rule 37); returns the paths it pushed out: the oldest of
    /// its own kind past that kind's cap, never one of the other kind.
    fn add_path(&mut self, path: Path) -> Vec<Path> {
        self.paths.retain(|p| *p != path);
        self.paths.insert(0, path);
        let direct = |p: &Path| matches!(p, Path::Direct(_));
        let kind = direct(&path);
        let cap = if kind {
            MAX_DIRECT_PATHS
        } else {
            MAX_RELAY_PATHS
        };
        let mut seen = 0_usize;
        let mut out = Vec::new();
        self.paths.retain(|p| {
            if direct(p) != kind {
                return true;
            }
            seen = seen.saturating_add(1);
            let keep = seen <= cap;
            if !keep {
                out.push(*p);
            }
            keep
        });
        out
    }
}

/// Why no peer was made (rule 34).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Refused;

/// What a new session needs from its peer.
pub(super) struct Meet {
    pub(super) node: NodeId,
    pub(super) statik: [u8; 32],
    pub(super) source: Source,
    pub(super) path: Path,
    /// A dial holds the peer from birth (rule 33).
    pub(super) dialed: bool,
}

/// Every link peer, the `PeerAddr` pool and the trusted set.
#[derive(Debug, Default)]
pub(super) struct Peers {
    map: BTreeMap<NodeId, Peer>,
    by_addr: BTreeMap<PeerAddr, NodeId>,
    by_static: BTreeMap<[u8; 32], NodeId>,
    /// The owner of each direct path (rules 37, 39): one peer's at most, so lookups by a
    /// source `ip:port` never scan the peers.
    by_direct: BTreeMap<Path, NodeId>,
    /// The peers whose candidate lists hold each address (16-link-handshake.md, rule 40),
    /// so an `INIT`'s check never scans the peers.
    by_candidate: BTreeMap<SocketAddr, BTreeSet<NodeId>>,
    /// Returned pool numbers; `next` is the first never given.
    free: BTreeSet<u16>,
    next: u16,
    trusted: BTreeSet<NodeId>,
    tag_keys: BTreeMap<NodeId, TagKey>,
}

impl Peers {
    pub(super) fn get(&self, node: &NodeId) -> Option<&Peer> {
        self.map.get(node)
    }

    pub(super) fn get_mut(&mut self, node: &NodeId) -> Option<&mut Peer> {
        self.map.get_mut(node)
    }

    pub(super) fn node_at(&self, addr: PeerAddr) -> Option<NodeId> {
        self.by_addr.get(&addr).copied()
    }

    /// The peer whose paths hold the direct `path`, if any (rules 37, 39).
    pub(super) fn at_direct(&self, path: Path) -> Option<(NodeId, &Peer)> {
        let node = self.by_direct.get(&path)?;
        self.map.get(node).map(|p| (*node, p))
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&NodeId, &Peer)> {
        self.map.iter()
    }

    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (&NodeId, &mut Peer)> {
        self.map.iter_mut()
    }

    /// Rule 5: the NodeId that holds `statik` now, if any.
    pub(super) fn owner_of(&self, statik: &[u8; 32]) -> Option<NodeId> {
        self.by_static.get(statik).copied()
    }

    pub(super) fn is_trusted(&self, node: &NodeId) -> bool {
        self.trusted.contains(node)
    }

    pub(super) fn tag_key(&self, node: &NodeId) -> Option<&TagKey> {
        self.tag_keys.get(node)
    }

    /// Replaces the trusted set (15-link.md › Handle). Over [`MAX_TRUSTED`] it fails and
    /// keeps the previous set. One Diffie-Hellman per NodeId, cached.
    pub(super) fn trust(&mut self, key: &NodeKey, nodes: Vec<NodeId>) -> Result<(), Refused> {
        let set: BTreeSet<NodeId> = nodes.into_iter().collect();
        if set.len() > MAX_TRUSTED {
            return Err(Refused);
        }
        self.tag_keys.retain(|n, _| set.contains(n));
        for node in &set {
            if !self.tag_keys.contains_key(node)
                && let Ok(k) = key.tag_key(node)
            {
                self.tag_keys.insert(*node, k);
            }
        }
        self.trusted = set;
        Ok(())
    }

    /// Rule 14: the trusted NodeIds whose paths hold `path`, at most [`TAG_CANDIDATES`],
    /// most recently active first.
    pub(super) fn trusted_at(&self, path: Path) -> Vec<NodeId> {
        if let Path::Direct(_) = path {
            let owner = self.at_direct(path).map(|(n, _)| n);
            return owner
                .filter(|n| self.trusted.contains(n))
                .into_iter()
                .collect();
        }
        let mut found: Vec<(Duration, NodeId)> = self
            .map
            .iter()
            .filter(|(n, p)| self.trusted.contains(*n) && p.paths.contains(&path))
            .map(|(n, p)| (p.active, *n))
            .collect();
        found.sort_by(|a, b| b.cmp(a));
        found
            .into_iter()
            .take(TAG_CANDIDATES)
            .map(|(_, n)| n)
            .collect()
    }

    /// The peer of a confirmed session (rules 32–35): the known one, updated, or a new one
    /// with a `PeerAddr`. Evicts per rule 34 to make room; the evicted peers' sessions go
    /// into `dropped`. [`Refused`] when no `PeerAddr` is free for this NodeId.
    pub(super) fn meet(
        &mut self,
        now: Duration,
        meet: &Meet,
        dropped: &mut Vec<SessionIndex>,
    ) -> Result<&mut Peer, Refused> {
        // Rule 5: `A` and `−A` never share a peer.
        if self.owner_of(&meet.statik).is_some_and(|n| n != meet.node) {
            return Err(Refused);
        }
        if !self.map.contains_key(&meet.node) {
            self.make(now, meet, dropped)?;
        }
        // Rules 37, 39: a direct address is one peer's; the newest handshake from it wins.
        self.join(meet.node, meet.path);
        let peer = self.map.get_mut(&meet.node).ok_or(Refused)?;
        peer.active = now;
        Ok(peer)
    }

    /// Rules 37, 39 and 13-path-control.md, rule 31: `path` joins `node`'s paths as the
    /// newest; another peer that had it as a direct path loses it.
    pub(super) fn join(&mut self, node: NodeId, path: Path) {
        if let Path::Direct(_) = path
            && let Some(old) = self.by_direct.insert(path, node)
            && old != node
            && let Some(p) = self.map.get_mut(&old)
        {
            p.paths.retain(|q| *q != path);
            p.probes.remove(&path);
        }
        let Some(peer) = self.map.get_mut(&node) else {
            return;
        };
        let out = peer.add_path(path);
        for gone in out {
            if self.by_direct.get(&gone) == Some(&node) {
                self.by_direct.remove(&gone);
            }
        }
    }

    /// 13-path-control.md, rule 35: `node` drops the path `path`.
    pub(super) fn drop_path(&mut self, node: NodeId, path: Path) {
        if let Some(peer) = self.map.get_mut(&node) {
            peer.paths.retain(|q| *q != path);
            peer.probes.remove(&path);
        }
        if self.by_direct.get(&path) == Some(&node) {
            self.by_direct.remove(&path);
        }
    }

    fn make(
        &mut self,
        now: Duration,
        meet: &Meet,
        dropped: &mut Vec<SessionIndex>,
    ) -> Result<(), Refused> {
        let trusted = self.trusted.contains(&meet.node);
        let grace = trusted || self.grace_room(now, meet.source);
        // Rule 34: a peer held from birth adds no unheld one.
        if !(grace || meet.dialed) && self.unheld(now) >= MAX_UNHELD {
            self.evict(now, meet.source, false, dropped);
        }
        // Rule 32: evicting a trusted peer frees no address an untrusted one may take.
        if !self.can_take(trusted) {
            self.evict(now, meet.source, !trusted, dropped);
        }
        let n = self.take(trusted).ok_or(Refused)?;
        let addr = PeerAddr::nth(n);
        let peer = Peer {
            addr,
            statik: meet.statik,
            sessions: Vec::new(),
            paths: Vec::new(),
            connections: 0,
            dial_until: None,
            grace_until: grace.then(|| now.saturating_add(PEER_GRACE)),
            source: meet.source,
            active: now,
            hello: None,
            last_init: None,
            probes: BTreeMap::new(),
            shown: None,
            current: None,
            punch: Punch::default(),
            init_on: None,
            moving: None,
        };
        self.by_addr.insert(addr, meet.node);
        self.by_static.insert(meet.statik, meet.node);
        self.map.insert(meet.node, peer);
        Ok(())
    }

    fn unheld(&self, now: Duration) -> usize {
        self.map.values().filter(|p| !p.held(now)).count()
    }

    /// Rule 33: room in grace for one more untrusted peer of `source`.
    fn grace_room(&self, now: Duration, source: Source) -> bool {
        let in_grace = |p: &&Peer| p.grace_until.is_some_and(|t| now < t);
        let untrusted = self
            .map
            .iter()
            .filter(|(n, p)| !self.trusted.contains(*n) && in_grace(p));
        let (mut total, mut here) = (0_usize, 0_usize);
        for (_, p) in untrusted {
            total = total.saturating_add(1);
            if p.source == source {
                here = here.saturating_add(1);
            }
        }
        total < GRACE_NODE && here < GRACE_PER_SOURCE
    }

    /// Rule 32: a trusted NodeId takes any free address; another one only outside the
    /// reserve of [`MAX_TRUSTED`]. A peer that left the trusted set counts as shared.
    fn can_take(&self, trusted: bool) -> bool {
        let used = self.map.len();
        if used >= MAX_PEERS {
            return false;
        }
        let shared = self
            .map
            .keys()
            .filter(|n| !self.trusted.contains(*n))
            .count();
        trusted || shared < MAX_PEERS.saturating_sub(MAX_TRUSTED)
    }

    fn take(&mut self, trusted: bool) -> Option<u16> {
        if !self.can_take(trusted) {
            return None;
        }
        if let Some(n) = self.free.pop_first() {
            return Some(n);
        }
        self.next = self.next.checked_add(1)?;
        Some(self.next)
    }

    /// Rule 34: drops the least recently active unheld peer of the source with the most
    /// unheld peers; on a tie, `source`'s own. Held peers are never evicted, nor trusted ones
    /// when `untrusted_only`.
    fn evict(
        &mut self,
        now: Duration,
        source: Source,
        untrusted_only: bool,
        dropped: &mut Vec<SessionIndex>,
    ) {
        let trusted = &self.trusted;
        let can_go =
            |n: &NodeId, p: &Peer| !p.held(now) && !(untrusted_only && trusted.contains(n));
        let mut counts: BTreeMap<Source, usize> = BTreeMap::new();
        for (_, p) in self.map.iter().filter(|(n, p)| can_go(n, p)) {
            let c = counts.entry(p.source).or_default();
            *c = c.saturating_add(1);
        }
        let own = counts.get(&source).copied().unwrap_or(0);
        let Some((victim, _)) = counts
            .into_iter()
            .filter(|(s, c)| *c > own || *s == source)
            .max_by_key(|(s, c)| (*c, *s == source))
        else {
            return;
        };
        let oldest = self
            .map
            .iter()
            .filter(|(n, p)| can_go(n, p) && p.source == victim)
            .min_by_key(|(_, p)| p.active)
            .map(|(n, _)| *n);
        if let Some(node) = oldest {
            self.remove(node, dropped);
        }
    }

    /// Removes a peer; its address returns to the pool, since an unheld peer has no QUIC
    /// connection that names it (rule 32).
    fn remove(&mut self, node: NodeId, dropped: &mut Vec<SessionIndex>) {
        let Some(peer) = self.map.remove(&node) else {
            return;
        };
        tracing::debug!(%node, "link peer evicted");
        self.by_addr.remove(&peer.addr);
        self.by_static.remove(&peer.statik);
        for path in &peer.paths {
            if self.by_direct.get(path) == Some(&node) {
                self.by_direct.remove(path);
            }
        }
        self.unindex(node, &peer.punch.cands);
        self.free.insert(peer.addr.number());
        dropped.extend(peer.sessions);
    }

    /// Rule 40: whether a connected peer has `addr` as a candidate. One lookup.
    pub(super) fn connected_candidate(&self, addr: SocketAddr) -> bool {
        self.by_candidate.get(&addr).is_some_and(|nodes| {
            nodes
                .iter()
                .any(|n| self.map.get(n).is_some_and(|p| p.connections > 0))
        })
    }

    /// A peer whose candidates hold `addr`, if any.
    #[cfg(test)]
    pub(super) fn candidate_of(&self, addr: SocketAddr) -> Option<NodeId> {
        self.by_candidate.get(&addr)?.first().copied()
    }

    /// `node`'s candidates become `list` (13-path-control.md, rule 29), indexed by address.
    pub(super) fn set_candidates(&mut self, node: NodeId, list: Vec<SocketAddr>) {
        let Some(peer) = self.map.get_mut(&node) else {
            return;
        };
        let old = std::mem::replace(&mut peer.punch.cands, list.clone());
        self.unindex(node, &old);
        for addr in list {
            self.by_candidate.entry(addr).or_default().insert(node);
        }
    }

    fn unindex(&mut self, node: NodeId, addrs: &[SocketAddr]) {
        for addr in addrs {
            if let Some(nodes) = self.by_candidate.get_mut(addr) {
                nodes.remove(&node);
                if nodes.is_empty() {
                    self.by_candidate.remove(addr);
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests;
