//! Link frames that come in: `INIT` through its checks and shares, `RESP`, `COOKIE_REPLY`,
//! `DATA` and `UNKNOWN_INDEX` (16-link-handshake.md, rules 4–7, 13–23, 31–35, 40).

use super::crypto::{open_cookie, seal_cookie};
use super::noise;
use super::origin::{Origin, Path};
use super::peers::Meet;
use super::session::{Born, Opened, Role, Session};
use super::{INIT_QUIET, LinkCore, LinkOutput, LinkReply, Slot};
use lattice_key::NodeId;
use lattice_relay_proto::{
    LinkCookieReply, LinkData, LinkInit, LinkMsg, LinkRecord, LinkResp, SessionIndex,
};
use lattice_transport::TransportError;
use std::time::Duration;

/// Half-open sessions node-wide and per source (rule 19).
const HALF_OPEN: usize = 1_024;
const HALF_OPEN_PER_SOURCE: usize = 16;
/// Noise X25519 operations an `INIT` costs the responder (rule 14).
const INIT_DH: u64 = 4;

/// What the budget lets an `INIT` do (rules 14–17).
enum Admit {
    Answer,
    Cookie([u8; 16]),
    /// It waits in the proven queue for its slot.
    Queued,
    Drop,
}

impl LinkCore {
    /// An `INIT`: `mac1` (rule 13), admission (rule 40), the shares (rules 14–17), then the
    /// handshake (rules 4, 5, 7, 18, 19).
    pub(super) fn on_init(&mut self, now: Duration, origin: Origin, init: &LinkInit) {
        let msg = LinkMsg::Init(init.clone());
        if !noise::mac1_ok(&msg, &self.mac1_key, init.mac1()) || !self.admits_init(&origin) {
            return;
        }
        match self.admit(now, origin, init, &msg) {
            Admit::Answer => {
                self.answer_init(now, origin, init);
            }
            Admit::Cookie(cookie) => self.cookie_reply(origin, init, &cookie),
            Admit::Queued => self.serve_proven(now),
            Admit::Drop => {}
        }
    }

    /// Rules 14, 17: answers the proven `INIT`s whose slot has come.
    pub(super) fn serve_proven(&mut self, now: Duration) {
        while let Some((origin, init)) = self.proven.poll(now) {
            self.answer_init(now, origin, &init);
        }
    }

    /// Rule 40: a raw `INIT` in relay mode only on a path or a candidate of a connected
    /// peer. Both checks are lookups.
    fn admits_init(&self, origin: &Origin) -> bool {
        let Path::Direct(addr) = origin.path() else {
            return true;
        };
        // 13-path-control.md, rule 37: none while direct is off.
        if self.direct_off() {
            return false;
        }
        self.regs.home().is_none()
            || self
                .peers
                .at_direct(origin.path())
                .is_some_and(|(_, p)| p.connections > 0)
            || self.peers.connected_candidate(addr)
    }

    /// Rules 14–16. The open share while it lasts; then, under load, a verified `tag`, a
    /// valid `mac2` into the fair queue, or a `COOKIE_REPLY` for an `INIT` without one.
    fn admit(
        &mut self,
        now: Duration,
        origin: Origin,
        init: &LinkInit,
        msg: &LinkMsg<'_>,
    ) -> Admit {
        if self.budget.take_open(now) {
            return Admit::Answer;
        }
        if self.tagged(now, &origin, init) {
            return Admit::Answer;
        }
        let Some(cookie) = self.cookies.cookie(now, &mut self.draw, &origin) else {
            return Admit::Drop;
        };
        if !noise::mac2_ok(msg, &cookie, init.mac2()) {
            return Admit::Cookie(cookie);
        }
        if self
            .proven
            .offer(now, origin.source(), (origin, init.clone()))
        {
            Admit::Queued
        } else {
            Admit::Drop
        }
    }

    /// Rule 14: the `tag` checked against the keys its source names, at most
    /// [`super::peers::TAG_CANDIDATES`] on a direct path and one on a relay path. A cached
    /// `ephemeral` or a used-up quota falls through.
    fn tagged(&mut self, now: Duration, origin: &Origin, init: &LinkInit) -> bool {
        let candidates: Vec<NodeId> = match origin.src() {
            Some(src) => self
                .peers
                .is_trusted(&src)
                .then_some(src)
                .into_iter()
                .collect(),
            None => self.peers.trusted_at(origin.path()),
        };
        let sender = init.sender().to_bytes();
        let mut found = None;
        for node in candidates {
            let Some(key) = self.peers.tag_key(&node) else {
                continue;
            };
            self.work.tags = self.work.tags.saturating_add(1);
            if key.verify(&self.public, init.ephemeral(), sender, init.tag()) {
                found = Some(node);
                break;
            }
        }
        let Some(node) = found else {
            return false;
        };
        let taken =
            !self.budget.replayed_tag(init.ephemeral()) && self.budget.take_trusted(now, node);
        if taken {
            self.work.trusted = self.work.trusted.saturating_add(1);
        }
        taken
    }

    /// Rule 15: the cookie of `origin`, sealed to the `mac1` it answers. No state.
    fn cookie_reply(&mut self, origin: Origin, init: &LinkInit, cookie: &[u8; 16]) {
        let Some(nonce) = self.draw.bytes() else {
            return;
        };
        let Some(sealed) = seal_cookie(&self.public, &nonce, init.mac1(), cookie) else {
            return;
        };
        let reply = LinkCookieReply::new(init.sender(), nonce, sealed);
        self.reply(origin, &LinkMsg::CookieReply(reply));
    }

    /// Runs the handshake and answers with `RESP`, keeping a half-open session (rule 19).
    fn answer_init(&mut self, now: Duration, origin: Origin, init: &LinkInit) -> Option<()> {
        self.work.dh = self.work.dh.saturating_add(INIT_DH);
        let draw = self.draw.fork()?;
        let (hs, remote, hello) = noise::read_init(draw, self.secret.as_bytes(), init)?;
        // Rules 4 and 7: a valid NodeId whose image is the static key that ran the handshake.
        if hello.node().x25519_public().ok()? != remote || hello.node() == self.key.node_id() {
            return None;
        }
        // On a relay path the `RECV` `src` is the NodeId the relay authenticated.
        if origin.src().is_some_and(|src| src != hello.node()) {
            return None;
        }
        // Rule 5: `A` and `−A` never share a peer.
        if self
            .peers
            .owner_of(&remote)
            .is_some_and(|n| n != hello.node())
        {
            return None;
        }
        // Rule 18: the same boot and a counter not above the stored one is a replay.
        let stored = self.peers.get(&hello.node()).and_then(|p| p.hello);
        if stored.is_some_and(|h| hello.replays(&h)) {
            return None;
        }
        self.make_half_open_room(now, &origin)?;
        let index = self.new_index()?;
        let (keys, resp) = noise::write_resp(hs, index, init.sender(), &remote)?;
        let born = Born::responder(
            hello,
            init.sender(),
            keys,
            remote,
            origin.path(),
            origin.source(),
        );
        let session = Session::new(born, now, self.wall_at(now));
        self.slots.insert(index, Slot::Session(Box::new(session)));
        self.reply(origin, &LinkMsg::Resp(resp));
        Some(())
    }

    /// Rule 19: a full table drops the oldest half-open session of the same source, else the
    /// `INIT`.
    fn make_half_open_room(&mut self, now: Duration, origin: &Origin) -> Option<()> {
        let source = origin.source();
        let half_open: Vec<(SessionIndex, Duration, bool)> = self
            .slots
            .iter()
            .filter_map(|(i, slot)| match slot {
                Slot::Session(s) if s.confirmed().is_none() => {
                    Some((*i, s.born(), s.source() == source))
                }
                Slot::Session(_) | Slot::Pending(_) => None,
            })
            .collect();
        let here = half_open.iter().filter(|(_, _, same)| *same).count();
        if half_open.len() < HALF_OPEN && here < HALF_OPEN_PER_SOURCE {
            return Some(());
        }
        let oldest = half_open
            .iter()
            .filter(|(_, born, same)| *same && now >= *born)
            .min_by_key(|(_, born, _)| *born)?;
        self.slots.remove(&oldest.0);
        Some(())
    }

    /// A `RESP` to one of our `INIT`s (rules 13, 20): the session is the initiator's, sends
    /// `CONFIRM` at once and makes or updates the peer.
    pub(super) fn on_resp(&mut self, now: Duration, origin: Origin, resp: &LinkResp) {
        let index = resp.receiver();
        let Some(Slot::Pending(pending)) = self.slots.get(&index) else {
            return;
        };
        // 13-path-control.md, rule 37: an `INIT` sent direct before off never wins.
        if self.direct_off() && matches!(pending.path, Path::Direct(_)) {
            return;
        }
        let msg = LinkMsg::Resp(resp.clone());
        if !noise::mac1_ok(&msg, &self.mac1_key, resp.mac1())
            || origin.src().is_some_and(|src| src != pending.node)
        {
            return;
        }
        let Some(Slot::Pending(pending)) = self.slots.remove(&index) else {
            return;
        };
        let Some(keys) = noise::read_resp(pending.hs, resp) else {
            return;
        };
        let born = Born::initiator(
            pending.node,
            resp.sender(),
            keys,
            self.public,
            pending.path,
            origin.source(),
        );
        let mut session = Session::new(born, now, self.wall_at(now));
        let confirm = session.seal(&LinkRecord::Confirm);
        self.slots.insert(index, Slot::Session(Box::new(session)));
        if let Some(confirm) = confirm {
            self.push(pending.path, pending.node, confirm);
        }
        self.confirmed(now, index);
    }

    /// A `COOKIE_REPLY` to one of our `INIT`s (rule 15): the cookie is kept for that path,
    /// and an `INIT` sent without one is resent with `mac2` at once, from the first message.
    pub(super) fn on_cookie_reply(&mut self, now: Duration, reply: &LinkCookieReply) {
        let index = reply.receiver();
        let Some(Slot::Pending(p)) = self.slots.get(&index) else {
            return;
        };
        let sealed = reply.sealed_cookie();
        let Some(cookie) = open_cookie(&p.responder, reply.nonce(), &p.mac1, sealed) else {
            return;
        };
        let (node, path, again) = (p.node, p.path, !p.after_cookie);
        self.given.insert(path, (cookie, now));
        if again {
            self.slots.remove(&index);
            self.init_with(now, node, path, Some(cookie));
        }
    }

    /// A `DATA` (rules 12, 20–22): opens under its session once per counter; the first one
    /// confirms a responder's session. An unknown index gets `UNKNOWN_INDEX`, rate-limited.
    pub(super) fn on_data(&mut self, now: Duration, origin: Origin, data: &LinkData<'_>) {
        let index = data.receiver();
        let live = match self.slots.get(&index) {
            Some(Slot::Session(s)) => self.keys_live(now, s),
            Some(Slot::Pending(_)) => return,
            None => {
                if self.budget.allow_unknown_index(now, origin.source()) {
                    self.reply(origin, &LinkMsg::UnknownIndex(index));
                }
                return;
            }
        };
        // Rule 25: dead keys open nothing, even before the tick that ends their session.
        let Some(Slot::Session(session)) = self.slots.get_mut(&index).filter(|_| live) else {
            return;
        };
        let node = session.node();
        if origin.src().is_some_and(|src| src != node) {
            return;
        }
        let record = match session.open(data, now) {
            Some(Opened::Confirmed(record)) => {
                self.confirmed(now, index);
                record
            }
            Some(Opened::Record(record)) => record,
            None => return,
        };
        match record {
            LinkRecord::Ping(t) => self.on_ping(now, (index, node), origin, t),
            LinkRecord::Pong(t) => self.on_pong(now, node, origin, t),
            LinkRecord::Candidates { seq, list } => self.on_candidates(now, node, seq, &list),
            LinkRecord::CandidatesAck(seq) => self.on_candidates_ack(node, seq),
            LinkRecord::Confirm => {}
        }
    }

    /// A session just confirmed (rules 20, 31–35): its peer is made or updated, a full pool
    /// refuses it, a dial for it ends, its connections are poked (rule 27).
    fn confirmed(&mut self, now: Duration, index: SessionIndex) {
        let Some(Slot::Session(s)) = self.slots.get(&index) else {
            return;
        };
        let (node, path, hello) = (s.node(), s.path(), s.hello());
        let ours = s.role() == Role::Initiator;
        let known = self
            .peers
            .get(&node)
            .is_some_and(|p| p.paths.contains(&path));
        let Ok(statik) = node.x25519_public() else {
            return;
        };
        let hold = self.dial_hold(&node);
        let meet = Meet {
            node,
            statik,
            source: s.source(),
            path,
            dialed: hold.is_some_and(|t| now < t),
        };
        let mut dropped = Vec::new();
        let met = self.peers.meet(now, &meet, &mut dropped).map(|peer| {
            peer.sessions.push(index);
            // Rule 18: a session that confirms late never lowers the stored counter.
            peer.hello = match (hello, peer.hello) {
                (Some(new), Some(old)) if new.replays(&old) => Some(old),
                (new, old) => new.or(old),
            };
            peer.dial_until = hold.max(peer.dial_until);
            (peer.addr, peer.connections > 0)
        });
        for i in dropped {
            self.slots.remove(&i);
        }
        self.drop_pendings(&node);
        self.attempts.remove(&node);
        let Ok((addr, poke)) = met else {
            tracing::debug!(%node, "link session refused: no free peer address");
            self.slots.remove(&index);
            self.refuse_dials(node);
            return;
        };
        self.adopt(now, node, path, (ours, known));
        self.report(node, poke);
        self.finish_dials(node, addr, path);
        self.answer_waits(now);
    }

    /// A confirmed session's handshake `path` and `node`'s current path (13-path-control.md,
    /// rule 21; rules 23, 37). `ours`: we initiated it; `known`: `path` was a path before.
    /// - A direct `path` that was no path: a handshake source is not proof, since a copy of
    ///   an `INIT` may come from anywhere. It is pinged now and becomes current on the sealed
    ///   `PONG` with that exact `t` from it (`on_pong`); with no current path, at once.
    /// - Otherwise it becomes current when the current path is gone or dead (a restart), or
    ///   when our own re-handshake on the direct current path and the relay confirmed
    ///   through the relay first (it failed on the direct path, rule 23).
    pub(super) fn adopt(
        &mut self,
        now: Duration,
        node: NodeId,
        path: Path,
        (ours, known): (bool, bool),
    ) {
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        if matches!(path, Path::Direct(_)) && !known && peer.current.is_some() {
            self.validate(now, node, path);
            return;
        }
        let live = peer.current.is_some_and(|c| {
            peer.paths.contains(&c) && !peer.probes.get(&c).is_some_and(|p| p.dead())
        });
        let failed = ours
            && matches!(path, Path::Relay(_))
            && peer.init_on.is_some_and(|d| peer.current == Some(d));
        if ours {
            peer.init_on = None;
        }
        if !live || failed {
            peer.current = Some(path);
        }
    }

    /// Our unanswered `INIT`s to `node`: a session confirmed, so their `RESP`s are moot.
    fn drop_pendings(&mut self, node: &NodeId) {
        self.slots
            .retain(|_, slot| !matches!(slot, Slot::Pending(p) if p.node == *node));
    }

    /// Rule 34: a refused session fails a local dial with `transport.unreachable`.
    fn refuse_dials(&mut self, node: NodeId) {
        let calls = self.take_dials(&node);
        for call in calls {
            let reply = LinkReply::Reached(Err(TransportError::Unreachable));
            self.outputs.push_back(LinkOutput::Reply { call, reply });
        }
    }

    /// Rule 23: an `UNKNOWN_INDEX` from a path of a peer whose remote index it names starts an
    /// `INIT` there, unless one went in the last [`INIT_QUIET`]. It removes nothing and moves
    /// no path: anyone can forge it.
    pub(super) fn on_unknown_index(&mut self, now: Duration, origin: Origin, index: SessionIndex) {
        let named =
            |slot: Option<&Slot>| matches!(slot, Some(Slot::Session(s)) if s.remote() == index);
        // One lookup, never a scan: the `RECV` `src`, or the owner of a direct path.
        let found = match origin.src() {
            Some(src) => self.peers.get(&src).map(|p| (src, p)),
            None => self.peers.at_direct(origin.path()),
        };
        let Some((node, peer)) = found.filter(|(_, p)| {
            p.paths.contains(&origin.path()) && p.sessions.iter().any(|i| named(self.slots.get(i)))
        }) else {
            return;
        };
        let quiet = peer
            .last_init
            .is_some_and(|t| now < t.saturating_add(INIT_QUIET));
        let held = peer.held(now);
        // Rule 36: no traffic to a peer the node does not hold.
        if quiet || !held {
            return;
        }
        self.start_attempt(now, node, Some(origin.path()));
    }
}
