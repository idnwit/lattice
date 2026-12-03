//! Direct paths (13-path-control.md, rules 26–36; 16-link-handshake.md, rules 37, 38, 40):
//! candidate lists as session records, their acks and resends, and punch rounds.
//!
//! Only a connected peer (a QUIC connection the host keeps) swaps lists and gets punched.
//! A punch ping is a `PING` record sealed under the session and sent raw to a candidate;
//! its `PONG` makes the direct path (`on_pong`).

use super::LinkCore;
use super::origin::Path;
use crate::core::relay::Registration;
use lattice_key::NodeId;
use lattice_relay_proto::{Candidates, LinkRecord, MAX_CANDIDATES};
use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::time::Duration;

/// Gap between punch `PING`s to one candidate (13-path-control.md, rule 30; proposed).
pub(super) const PUNCH_INTERVAL: Duration = Duration::from_millis(100);
/// Length of one punch round (rule 30; proposed).
pub(super) const PUNCH_BUDGET: Duration = Duration::from_secs(5);
/// At most one punch round per peer this often (rule 30).
pub(super) const ROUND_GAP: Duration = Duration::from_secs(30);
/// At most one changed list accepted per peer this often (rule 28).
const CHANGE_GAP: Duration = Duration::from_secs(5);
/// Resends of an unacked list, one per `TICK` (rule 28).
const RESENDS: u8 = 6;

/// Rule 37's `PING`s back waiting for their `PONG`, per peer (16-link-handshake.md,
/// rule 37; proposed): the oldest goes first.
pub(super) const MAX_BACKS: usize = 4;

/// The list we last announced to a peer (rules 28, 33).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outgoing {
    seq: u64,
    list: Vec<SocketAddr>,
    resends: u8,
    acked: bool,
}

/// One peer's candidates and punch state (rules 28–35).
#[derive(Debug, Default)]
pub(super) struct Punch {
    /// The peer's candidates, from its last accepted list (rule 29).
    pub(super) cands: Vec<SocketAddr>,
    /// The highest `seq` accepted from it (rule 32).
    seq_in: Option<u64>,
    /// When we last accepted a changed list (rule 28).
    changed_at: Option<Duration>,
    out: Option<Outgoing>,
    /// The running round's end and its next punch (rule 30).
    round: Option<(Duration, Duration)>,
    last_round: Option<Duration>,
    /// A round deferred by [`ROUND_GAP`] (rule 30).
    due: Option<Duration>,
    /// Per candidate, the first and last `t` of this round's punch pings to it (rule 31).
    stamps: BTreeMap<SocketAddr, (u64, u64)>,
    /// Rule 37's `PING`s back, each `(address, t)`, at most [`MAX_BACKS`].
    pub(super) backs: VecDeque<(SocketAddr, u64)>,
    /// When each round started (tests).
    #[cfg(test)]
    starts: Vec<Duration>,
}

impl Punch {
    /// When this peer next needs a timer.
    pub(super) fn deadline(&self) -> Option<Duration> {
        self.round
            .map(|(_, next)| next)
            .into_iter()
            .chain(self.due)
            .min()
    }

    /// The connection is gone: no round runs or waits, and no raw `PING` of ours is still
    /// answered (rule 30).
    pub(super) fn stop(&mut self) {
        self.round = None;
        self.due = None;
        self.stamps.clear();
        self.backs.clear();
    }

    /// Whether a `PONG` with `t` from `addr` answers one of our raw `PING`s to it: a punch
    /// ping of this round (rule 31), or exactly a `PING` back (rule 37).
    pub(super) fn answers(&self, addr: SocketAddr, t: u64) -> bool {
        let punched = self
            .stamps
            .get(&addr)
            .is_some_and(|(first, last)| t.wrapping_sub(*first) <= last.wrapping_sub(*first));
        punched || self.backs.contains(&(addr, t))
    }

    /// The path to `addr` came up: no more raw pings to it are answered.
    pub(super) fn made(&mut self, addr: SocketAddr) {
        self.stamps.remove(&addr);
        self.backs.retain(|(a, _)| *a != addr);
    }

    /// Records a punch ping with `t` to the candidate `addr`; at most one entry per
    /// candidate (rule 31).
    fn stamped(&mut self, addr: SocketAddr, t: u64) {
        if self.stamps.len() >= MAX_CANDIDATES && !self.stamps.contains_key(&addr) {
            return;
        }
        let e = self.stamps.entry(addr).or_insert((t, t));
        e.1 = t;
    }

    /// Records rule 37's `PING` back with `t` to `addr`.
    fn backed(&mut self, addr: SocketAddr, t: u64) {
        if self.backs.len() >= MAX_BACKS {
            self.backs.pop_front();
        }
        self.backs.push_back((addr, t));
    }

    /// The last punch ping's `t` to `addr`, if any.
    #[cfg(test)]
    pub(super) fn last_stamp(&self, addr: SocketAddr) -> Option<u64> {
        self.stamps.get(&addr).map(|(_, last)| *last)
    }

    pub(super) fn is_candidate(&self, addr: SocketAddr) -> bool {
        self.cands.contains(&addr)
    }
}

impl LinkCore {
    /// Rule 26: the observed address of each registration (home first), then the LAN
    /// addresses; duplicates drop, the first [`MAX_CANDIDATES`] stay.
    fn own_candidates(&self) -> Vec<SocketAddr> {
        let observed = self
            .regs
            .statuses()
            .into_iter()
            .filter_map(|s| match s.registration() {
                Registration::Registered { observed } => Some(observed),
                _ => None,
            });
        let mut list: Vec<SocketAddr> = Vec::new();
        for addr in observed.chain(self.lan.iter().copied()) {
            let addr = Path::direct(addr).addr();
            if !list.contains(&addr) && Candidates::try_new(vec![addr]).is_some() {
                list.push(addr);
            }
        }
        list.truncate(MAX_CANDIDATES);
        list
    }

    /// The LAN addresses the socket shell listed (rule 26; 12-node.md, rule 19a).
    pub fn set_lan(&mut self, addrs: Vec<SocketAddr>) {
        self.lan = addrs;
    }

    /// Rule 28: our list to a connected peer with a relay path, on its current path; an
    /// unchanged list keeps its `seq`. Starts a punch round (rule 30).
    pub(super) fn announce(&mut self, now: Duration, node: NodeId) {
        if self.direct_off() {
            return;
        }
        let relayed = self.peers.get(&node).is_some_and(|p| {
            p.connections > 0 && p.paths.iter().any(|q| matches!(q, Path::Relay(_)))
        });
        if !relayed {
            return;
        }
        let list = self.own_candidates();
        let wall = self.wall_at(now);
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        let seq = match &peer.punch.out {
            Some(out) if out.list == list => out.seq,
            _ => {
                // Rule 33: the wall clock in ms, or the last `seq` + 1.
                self.cand_seq = wall.max(self.cand_seq.saturating_add(1));
                self.cand_seq
            }
        };
        peer.punch.out = Some(Outgoing {
            seq,
            list,
            resends: 0,
            acked: false,
        });
        self.send_list(now, node);
        self.start_round(now, node);
    }

    /// Our outgoing list to `node`, as a session record on its current path.
    fn send_list(&mut self, now: Duration, node: NodeId) {
        if self.direct_off() {
            return;
        }
        let out = self.peers.get(&node).and_then(|p| p.punch.out.clone());
        let Some(list) = out.and_then(|o| Candidates::try_new(o.list).map(|l| (o.seq, l))) else {
            return;
        };
        let (seq, list) = list;
        self.seal_record(now, node, LinkRecord::Candidates { seq, list });
    }

    /// `record` sealed under the session we send on to `node`, on its current path.
    pub(super) fn seal_record(&mut self, now: Duration, node: NodeId, record: LinkRecord) {
        let (Some(index), Some(path)) = (self.send_index(now, &node), self.current_path(&node))
        else {
            return;
        };
        self.seal_to(index, path, record);
    }

    /// Rules 28, 29, 32: a list from `node`'s session. Dropped when the peer is not
    /// connected or `seq` is stale; a resend is acked only; a changed list within
    /// [`CHANGE_GAP`] of the last one is refused, unacked. An accepted changed list is
    /// answered with ours.
    pub(super) fn on_candidates(
        &mut self,
        now: Duration,
        node: NodeId,
        seq: u64,
        list: &Candidates,
    ) {
        if self.direct_off() {
            return;
        }
        let Some(peer) = self.peers.get_mut(&node).filter(|p| p.connections > 0) else {
            return;
        };
        let p = &mut peer.punch;
        if p.seq_in.is_some_and(|s| seq < s) {
            return;
        }
        let list = received(list);
        let changed = list != p.cands && p.seq_in != Some(seq);
        if changed
            && p.changed_at
                .is_some_and(|t| now < t.saturating_add(CHANGE_GAP))
        {
            return;
        }
        p.seq_in = Some(seq);
        if changed {
            p.changed_at = Some(now);
            self.peers.set_candidates(node, list);
        }
        self.seal_record(now, node, LinkRecord::CandidatesAck(seq));
        if changed {
            self.announce(now, node);
        }
    }

    /// Rule 28: the ack of our last list.
    pub(super) fn on_candidates_ack(&mut self, node: NodeId, seq: u64) {
        if let Some(out) = self
            .peers
            .get_mut(&node)
            .and_then(|p| p.punch.out.as_mut())
            .filter(|o| o.seq == seq)
        {
            out.acked = true;
        }
    }

    /// Rule 28, every `TICK`: an unacked list goes again, at most [`RESENDS`] times.
    pub(super) fn resend_lists(&mut self, now: Duration) {
        let mut due = Vec::new();
        for (node, peer) in self.peers.iter_mut() {
            if let Some(out) = peer
                .punch
                .out
                .as_mut()
                .filter(|o| !o.acked && o.resends < RESENDS)
                && peer.connections > 0
            {
                out.resends = out.resends.saturating_add(1);
                due.push(*node);
            }
        }
        for node in due {
            self.send_list(now, node);
        }
    }

    /// Rule 30: a round for a connected peer, with its full budget; within [`ROUND_GAP`] of
    /// the last one it waits until then.
    pub(super) fn start_round(&mut self, now: Duration, node: NodeId) {
        if self.direct_off() {
            return;
        }
        let Some(peer) = self.peers.get_mut(&node).filter(|p| p.connections > 0) else {
            return;
        };
        let p = &mut peer.punch;
        let free = p.last_round.map(|t| t.saturating_add(ROUND_GAP));
        if let Some(at) = free.filter(|at| now < *at) {
            p.due = Some(at);
            return;
        }
        p.last_round = Some(now);
        #[cfg(test)]
        p.starts.push(now);
        p.due = None;
        p.round = Some((now.saturating_add(PUNCH_BUDGET), now));
        p.stamps.clear();
    }

    /// Rule 30 at a deadline: rounds that waited start; each running round pings every
    /// candidate without a direct path, raw, with a fresh `t`, every [`PUNCH_INTERVAL`].
    pub(super) fn punch_tick(&mut self, now: Duration) {
        let waited: Vec<NodeId> = self
            .peers
            .iter()
            .filter(|(_, p)| p.punch.due.is_some_and(|t| t <= now))
            .map(|(n, _)| *n)
            .collect();
        for node in waited {
            self.start_round(now, node);
        }
        let mut pings = Vec::new();
        for (node, peer) in self.peers.iter_mut() {
            let Some((until, _)) = peer.punch.round.filter(|(_, next)| *next <= now) else {
                continue;
            };
            if peer.connections == 0 || now >= until {
                peer.punch.round = None;
                continue;
            }
            peer.punch.round = Some((until, now.saturating_add(PUNCH_INTERVAL)));
            let open = peer.punch.cands.iter().copied();
            let unpunched = open.filter(|c| !peer.paths.contains(&Path::Direct(*c)));
            pings.extend(unpunched.map(|c| (*node, c)));
        }
        for (node, addr) in pings {
            self.raw_ping(now, node, addr);
        }
    }

    /// A punch ping: a `PING` under `node`'s send session, raw to the candidate `addr`, its
    /// `t` kept (rule 31).
    pub(super) fn raw_ping(&mut self, now: Duration, node: NodeId, addr: SocketAddr) {
        let t = self.stamp(now);
        let Some(index) = self.send_index(now, &node) else {
            return;
        };
        if let Some(p) = self.peers.get_mut(&node) {
            p.punch.stamped(addr, t);
        }
        self.seal_to(index, Path::Direct(addr), LinkRecord::Ping(t));
    }

    /// 16-link-handshake.md, rule 37: one `PING` back to a connected peer's new address
    /// `addr`, its exact `t` kept.
    pub(super) fn ping_back(&mut self, now: Duration, node: NodeId, addr: SocketAddr) {
        let t = self.stamp(now);
        let Some(index) = self.send_index(now, &node) else {
            return;
        };
        if let Some(p) = self.peers.get_mut(&node) {
            p.punch.backed(addr, t);
        }
        self.seal_to(index, Path::Direct(addr), LinkRecord::Ping(t));
    }

    /// The earliest punch deadline of any peer.
    pub(super) fn punch_deadline(&self) -> Option<Duration> {
        self.peers
            .iter()
            .filter_map(|(_, p)| p.punch.deadline())
            .min()
    }
}

/// Rule 27 on receipt: the list in its wire form without loopback, IPv4 link-local and
/// repeated addresses, which no peer reaches us on.
fn received(list: &Candidates) -> Vec<SocketAddr> {
    let mut out: Vec<SocketAddr> = Vec::new();
    for addr in list.addrs() {
        let addr = Path::direct(*addr).addr();
        let local = match addr.ip() {
            std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => v6.is_loopback(),
        };
        if !local && !out.contains(&addr) {
            out.push(addr);
        }
    }
    out
}

#[cfg(test)]
mod tests;
