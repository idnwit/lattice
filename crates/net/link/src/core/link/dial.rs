//! The dial flow and the `INIT`s we send: `reach`, the probe and its `COOKIE`, the relay leg,
//! retries, `DIAL_BUDGET`, `session` and held peers' re-handshakes (16-link-handshake.md,
//! rules 23, 28–29, 42–50; 15-link.md, rule 19).

use super::budget::COOKIE_LIFE;
use super::noise::{self, Hello};
use super::origin::Path;
use super::{
    CallId, LinkCall, LinkCore, LinkOutput, LinkReply, Pending, Reached, Slot, Transmit, Trusted,
};
use crate::core::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::{LinkMsg, ProbeAnswer, encode_probe, probe_answer};
use lattice_transport::{PathKind, TransportError};
use std::net::SocketAddr;
use std::time::Duration;

/// A dial ends here, counted from its start (rule 29; 01-transport.md, rule 3).
pub(super) const DIAL_BUDGET: Duration = Duration::from_secs(5);
/// A dial's `INIT` is resent this long after the first while no `RESP` came (rule 28).
const INIT_RETRIES: [Duration; 4] = [
    Duration::from_millis(300),
    Duration::from_millis(900),
    Duration::from_millis(2_100),
    Duration::from_millis(4_500),
];
/// A held peer's re-handshake retries after these gaps, then every last one (rule 29).
const REHANDSHAKE_GAPS: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(5),
];

/// The relay side of a dial (rules 42–44).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leg {
    /// Our own home relay: the `INIT` waits for its `REG_OK` (rule 42).
    Home(SocketAddr),
    /// The probe went out; no `COOKIE` yet (rule 43).
    Probing,
    /// A `COOKIE` matched: registered or registering here (rule 44).
    Relay(SocketAddr),
    /// No relay leg: the `COOKIE` refused it.
    Off,
}

/// One running `reach` (rules 42–50).
#[derive(Debug)]
pub(super) struct Dial {
    call: CallId,
    node: NodeId,
    addr: SocketAddr,
    pin: Option<NodeId>,
    start: Duration,
    leg: Leg,
    /// The nonces of our probes, for the `COOKIE` that answers one.
    nonces: Vec<[u8; 16]>,
    /// The retries sent so far (rule 28).
    tries: usize,
    error: Option<TransportError>,
    /// The relay id a `COOKIE` taught for an unpinned `host:port` (rule 46).
    learned: Option<NodeId>,
}

impl Dial {
    /// The next retry, else the budget.
    pub(super) fn deadline(&self) -> Duration {
        let end = self.end();
        INIT_RETRIES
            .get(self.tries)
            .map_or(end, |at| self.start.saturating_add(*at).min(end))
    }

    fn end(&self) -> Duration {
        self.start.saturating_add(DIAL_BUDGET)
    }

    /// The relay this dial registered at, if any.
    pub(super) fn relay(&self) -> Option<SocketAddr> {
        match self.leg {
            Leg::Relay(a) => Some(a),
            Leg::Home(_) | Leg::Probing | Leg::Off => None,
        }
    }
}

/// A held peer's re-handshake (rules 23, 24, 29).
#[derive(Debug, Clone, Copy)]
pub(super) struct Attempt {
    start: Duration,
    tries: usize,
    next: Duration,
}

impl Attempt {
    pub(super) fn next(&self) -> Option<Duration> {
        Some(self.next)
    }
}

fn gap(tries: usize) -> Duration {
    let last = REHANDSHAKE_GAPS.len().saturating_sub(1);
    REHANDSHAKE_GAPS
        .get(tries.min(last))
        .copied()
        .unwrap_or(DIAL_BUDGET)
}

/// A `session` call waiting for its relay registration's `REG_OK` (rule 47).
#[derive(Debug, Clone, Copy)]
pub(super) struct Wait {
    call: CallId,
    node: NodeId,
    until: Duration,
}

/// Whether a peer can take QUIC now (15-link.md, rule 19).
enum Ready {
    Now(super::PeerAddr),
    AfterRegOk,
    Never,
}

impl LinkCore {
    /// A `LinkHandle` request (15-link.md › Handle), answered by [`LinkOutput::Reply`].
    pub fn command(&mut self, now: Duration, call: CallId, request: LinkCall) {
        match request {
            LinkCall::Reach { node, addr, pin } => self.reach(now, call, node, addr, pin),
            LinkCall::Trust(nodes) => {
                let trusted = match self.peers.trust(&self.key, nodes) {
                    Ok(()) => Trusted::Replaced,
                    Err(_) => Trusted::OverCap,
                };
                let reply = LinkReply::Trusted(trusted);
                self.outputs.push_back(LinkOutput::Reply { call, reply });
            }
            LinkCall::SetHome(relay) => {
                let old = self.regs.home();
                if self.regs.set_home(relay) {
                    tracing::info!(relay = ?relay.map(|r| r.addr()), "home relay set");
                    self.home_moved(old);
                }
                // A cleared home registration no peer path uses ends now (15-link.md › Handle).
                self.prune_regs();
                self.drive_regs(now);
                // The caller sees the new statuses once its call returns (12-node.md, rule 19).
                self.publish_relays();
                let reply = LinkReply::HomeSet;
                self.outputs.push_back(LinkOutput::Reply { call, reply });
            }
            LinkCall::TestHome => self.test_home(now, call),
            LinkCall::SetDirect(direct) => {
                self.set_direct(now, direct);
                let reply = LinkReply::DirectSet;
                self.outputs.push_back(LinkOutput::Reply { call, reply });
            }
        }
    }

    /// A session for `node` (15-link.md, rule 19), answered by [`LinkOutput::Session`]: its
    /// `PeerAddr` once its path can send, `transport.unreachable` without a session.
    pub fn session(&mut self, now: Duration, call: CallId, node: NodeId) {
        match self.ready(now, &node) {
            Ready::Now(peer) => self.outputs.push_back(LinkOutput::Session {
                call,
                result: Ok(peer),
            }),
            Ready::AfterRegOk => self.waits.push(Wait {
                call,
                node,
                until: now.saturating_add(DIAL_BUDGET),
            }),
            Ready::Never => self.outputs.push_back(LinkOutput::Session {
                call,
                result: Err(TransportError::Unreachable),
            }),
        }
    }

    fn ready(&self, now: Duration, node: &NodeId) -> Ready {
        let Some(peer) = self.peers.get(node) else {
            return Ready::Never;
        };
        if self.send_index(now, node).is_none() {
            return Ready::Never;
        }
        let Some(path) = self.current_path(node) else {
            return Ready::Never;
        };
        match path {
            Path::Direct(_) => Ready::Now(peer.addr),
            Path::Relay(r) if self.regs.registered(r) => Ready::Now(peer.addr),
            Path::Relay(r) if self.regs.stopped(r).is_some() => Ready::Never,
            Path::Relay(_) => Ready::AfterRegOk,
        }
    }

    /// Answers the waiting `session` calls that can go now or ran out of time.
    pub(super) fn answer_waits(&mut self, now: Duration) {
        let waits = std::mem::take(&mut self.waits);
        for wait in waits {
            let result = match self.ready(now, &wait.node) {
                Ready::Now(peer) => Ok(peer),
                Ready::AfterRegOk if now < wait.until => {
                    self.waits.push(wait);
                    continue;
                }
                Ready::AfterRegOk | Ready::Never => Err(TransportError::Unreachable),
            };
            let call = wait.call;
            self.outputs.push_back(LinkOutput::Session { call, result });
        }
    }

    /// Rules 42–43: the home relay waits for its `REG_OK`; any other `host:port` gets one
    /// flight, a probe and an `INIT`. A NodeId refused by rule 4 fails at once.
    fn reach(
        &mut self,
        now: Duration,
        call: CallId,
        node: NodeId,
        addr: SocketAddr,
        pin: Option<NodeId>,
    ) {
        if node.x25519_public().is_err() || node == self.key.node_id() {
            let reply = LinkReply::Reached(Err(TransportError::Unreachable));
            self.outputs.push_back(LinkOutput::Reply { call, reply });
            return;
        }
        let home = self.regs.home().filter(|h| same_endpoint(*h, addr));
        let mut dial = Dial {
            call,
            node,
            addr: Path::direct(addr).addr(),
            pin,
            start: now,
            leg: home.map_or(Leg::Probing, Leg::Home),
            nonces: Vec::new(),
            tries: 0,
            error: None,
            learned: None,
        };
        if let Some(peer) = self.peers.get_mut(&node) {
            peer.dial_until = Some(dial.end());
        }
        self.dial_flight(now, &mut dial);
        self.dials.push(dial);
    }

    /// One flight of a dial: the relay leg's `INIT` once registered, else a probe; and an
    /// `INIT` to `host:port` itself (rules 42–44).
    fn dial_flight(&mut self, now: Duration, dial: &mut Dial) {
        match dial.leg {
            Leg::Home(relay) | Leg::Relay(relay) => {
                if self.regs.registered(relay) {
                    self.send_init(now, dial.node, Path::relay(relay));
                }
            }
            Leg::Probing => self.probe(now, dial),
            Leg::Off => {}
        }
        if !matches!(dial.leg, Leg::Home(_)) {
            self.send_init(now, dial.node, Path::Direct(dial.addr));
        }
    }

    /// An anonymous relay probe to `host:port` (rule 43; Relay rule 29).
    fn probe(&mut self, now: Duration, dial: &mut Dial) {
        let Some(nonce) = self.draw.bytes() else {
            return;
        };
        let mut bytes = Vec::new();
        encode_probe(nonce, self.wall_at(now) / 1000, &mut bytes);
        dial.nonces.push(nonce);
        self.transmits.push_back(Transmit {
            to: dial.addr,
            bytes,
        });
    }

    /// Rule 44: a `COOKIE` answering a dial's probe. With a pin, the dial registers only
    /// when the relay id equals it; without one, with the `COOKIE`'s id.
    pub(super) fn probe_answered(&mut self, _now: Duration, from: SocketAddr, bytes: &[u8]) {
        let mut dials = std::mem::take(&mut self.dials);
        for dial in &mut dials {
            if dial.leg != Leg::Probing || !same_endpoint(dial.addr, from) {
                continue;
            }
            let Some(answer) = probe_answer(bytes, &dial.nonces) else {
                continue;
            };
            let id = match (answer, dial.pin) {
                (ProbeAnswer::Relay(id), Some(pin)) if id != pin => {
                    Err(TransportError::RelayIdMismatch)
                }
                (ProbeAnswer::Relay(id), _) => Ok(id),
                (ProbeAnswer::RelayNoId, Some(_)) => Err(TransportError::RelayIdMismatch),
                // Rule 50: only a mismatch has its own code.
                (ProbeAnswer::RelayNoId, None) => Err(TransportError::Unreachable),
            };
            match id.and_then(|id| self.regs.acquire(dial.addr, id).map(|()| id)) {
                Ok(id) => {
                    dial.leg = Leg::Relay(dial.addr);
                    dial.learned = dial.pin.is_none().then_some(id);
                }
                Err(e) => {
                    dial.leg = Leg::Off;
                    dial.error = Some(e);
                }
            }
        }
        self.dials.append(&mut dials);
    }

    /// The relay at `path` registered: its dials send their `INIT` through `SEND` now
    /// (rules 42, 44).
    pub(super) fn dial_leg_up(&mut self, now: Duration, path: Path) {
        let nodes: Vec<NodeId> = self
            .dials
            .iter()
            .filter(|d| match d.leg {
                Leg::Home(r) | Leg::Relay(r) => Path::relay(r) == path,
                Leg::Probing | Leg::Off => false,
            })
            .map(|d| d.node)
            .collect();
        for node in nodes {
            self.send_init(now, node, path);
        }
    }

    /// Retries due dials and fails those at [`DIAL_BUDGET`] (rules 28, 29, 50).
    pub(super) fn drive_dials(&mut self, now: Duration) {
        let dials = std::mem::take(&mut self.dials);
        for mut dial in dials {
            if now >= dial.end() {
                let stopped = dial.relay().and_then(|r| self.regs.stopped(r));
                // Rule 50: `relay.id_mismatch`, else `transport.unreachable`.
                let error = match dial.error.or(stopped) {
                    Some(TransportError::RelayIdMismatch) => TransportError::RelayIdMismatch,
                    _ => TransportError::Unreachable,
                };
                tracing::debug!(node = %dial.node, ?error, "link dial failed at its budget");
                let reply = LinkReply::Reached(Err(error));
                self.outputs.push_back(LinkOutput::Reply {
                    call: dial.call,
                    reply,
                });
                continue;
            }
            if now >= dial.deadline() {
                dial.tries = dial.tries.saturating_add(1);
                self.dial_flight(now, &mut dial);
            }
            self.dials.push(dial);
        }
    }

    /// A session for `node` confirmed on `path`: its dials end with `Reached` (rules 45–46).
    /// A direct answer drops the relay leg.
    pub(super) fn finish_dials(&mut self, node: NodeId, peer: super::PeerAddr, path: Path) {
        let (done, rest): (Vec<Dial>, Vec<Dial>) = std::mem::take(&mut self.dials)
            .into_iter()
            .partition(|d| d.node == node);
        self.dials = rest;
        for dial in done {
            let (kind, relay_id) = match path {
                Path::Direct(_) => (PathKind::Direct, None),
                // Rule 46: only a session through the relay that taught the id.
                Path::Relay(_) => {
                    let through = matches!(dial.leg, Leg::Relay(r) if Path::relay(r) == path);
                    (PathKind::Relay, dial.learned.filter(|_| through))
                }
            };
            let reached = Reached {
                peer,
                relay_id,
                kind,
            };
            let reply = LinkReply::Reached(Ok(reached));
            self.outputs.push_back(LinkOutput::Reply {
                call: dial.call,
                reply,
            });
        }
    }

    /// Ends the dials for `node`, giving back their calls.
    pub(super) fn take_dials(&mut self, node: &NodeId) -> Vec<CallId> {
        let (done, rest): (Vec<Dial>, Vec<Dial>) = std::mem::take(&mut self.dials)
            .into_iter()
            .partition(|d| d.node == *node);
        self.dials = rest;
        done.into_iter().map(|d| d.call).collect()
    }

    /// The end of a dial's hold on `node`, if a dial for it runs (rule 33).
    pub(super) fn dial_hold(&self, node: &NodeId) -> Option<Duration> {
        self.dials
            .iter()
            .filter(|d| d.node == *node)
            .map(Dial::end)
            .max()
    }

    /// Rules 23, 24, 29: a held peer re-handshakes now, then on the gaps of rule 29 until a
    /// session confirms or it is no longer held. `via` is the path an `UNKNOWN_INDEX` came by.
    pub(super) fn start_attempt(&mut self, now: Duration, node: NodeId, via: Option<Path>) {
        if self.attempts.contains_key(&node) {
            if let Some(via) = via {
                self.rehandshake(now, node, Some(via));
            }
            return;
        }
        self.rehandshake(now, node, via);
        let attempt = Attempt {
            start: now,
            tries: 0,
            next: now.saturating_add(gap(0)),
        };
        self.attempts.insert(node, attempt);
    }

    /// Retries due re-handshakes; ends those whose peer confirmed a newer session or is no
    /// longer held (rule 29).
    pub(super) fn drive_attempts(&mut self, now: Duration) {
        let attempts = std::mem::take(&mut self.attempts);
        for (node, mut attempt) in attempts {
            let Some(peer) = self.peers.get(&node) else {
                continue;
            };
            let renewed = peer
                .sessions
                .iter()
                .filter_map(|i| self.sending(i))
                .any(|s| s.confirmed().is_some_and(|c| c >= attempt.start));
            if renewed || !peer.held(now) {
                continue;
            }
            if now >= attempt.next {
                attempt.tries = attempt.tries.saturating_add(1);
                attempt.next = now.saturating_add(gap(attempt.tries));
                self.rehandshake(now, node, None);
            }
            self.attempts.insert(node, attempt);
        }
    }

    /// `INIT`s to a peer: on `via` or its current path, and through its relay path when it
    /// has one (rule 23).
    fn rehandshake(&mut self, now: Duration, node: NodeId, via: Option<Path>) {
        let current = self.current_path(&node);
        let Some(peer) = self.peers.get_mut(&node) else {
            return;
        };
        peer.last_init = Some(now);
        let first = via.or(current);
        let relay = peer
            .paths
            .iter()
            .copied()
            .find(|p| matches!(p, Path::Relay(_)));
        // Rule 23: whether this re-handshake also tries the direct path (`adopt`).
        peer.init_on = first.filter(|p| matches!(p, Path::Direct(_)) && relay.is_some());
        let mut paths: Vec<Path> = first.into_iter().chain(relay).collect();
        paths.dedup();
        for path in paths {
            self.send_init(now, node, path);
        }
    }

    /// Sends an `INIT` to `node` on `path` with a fresh ephemeral, index and counter
    /// (rules 7–9, 11, 28); a cookie the responder gave for `path` fills `mac2` (rule 15).
    pub(super) fn send_init(&mut self, now: Duration, node: NodeId, path: Path) {
        let cookie = self
            .given
            .get(&path)
            .filter(|(_, at)| now < at.saturating_add(COOKIE_LIFE))
            .map(|(c, _)| *c);
        self.init_with(now, node, path, cookie);
    }

    pub(super) fn init_with(
        &mut self,
        now: Duration,
        node: NodeId,
        path: Path,
        cookie: Option<[u8; 16]>,
    ) -> Option<()> {
        // 13-path-control.md, rule 37: no direct `INIT` while off.
        if self.direct_off() && matches!(path, Path::Direct(_)) {
            return None;
        }
        let responder = node.x25519_public().ok()?;
        let draw = self.draw.fork()?;
        let index = self.new_index()?;
        let hello: Hello = self.next_hello();
        let (hs, parts) =
            noise::start_init(draw, self.secret.as_bytes(), &responder, &hello, index)?;
        let tag = match self.peers.tag_key(&node) {
            Some(k) => k.tag(&responder, parts.ephemeral(), index.to_bytes()),
            None => self.draw.bytes()?,
        };
        let init = noise::finish_init(&parts, tag, &responder, cookie.as_ref());
        let pending = Pending {
            hs,
            node,
            responder,
            path,
            mac1: *init.mac1(),
            sent: now,
            after_cookie: cookie.is_some(),
        };
        self.slots.insert(index, Slot::Pending(Box::new(pending)));
        let mut bytes = Vec::new();
        LinkMsg::Init(init).encode(&mut bytes);
        self.push(path, node, bytes);
        Some(())
    }
}
