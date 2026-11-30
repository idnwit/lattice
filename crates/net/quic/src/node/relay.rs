//! Relay commands of `Node`: registration waits of dials, relay probes, pins, statuses
//! (12-node.md, rules 8, 9 and 19; 01-transport.md, Connect sequence step 3).

use super::{CallId, Cmd, ConnKey, Node, Output, Value};
use crate::core::netcore::Ready;
use crate::msg::same_endpoint;
use lattice_key::NodeId;
use lattice_relay_proto::{encode_probe, probe_answer};
use lattice_transport::TransportError;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

/// How long `connect` waits for the relay registration before it fails with
/// `transport.unreachable` or `relay.id_mismatch` (01-transport.md, Connect sequence
/// step 3).
pub(crate) const REGISTER_WAIT: Duration = Duration::from_secs(5);

/// Gap before the second probe; each later gap doubles: probes at 0, 0.3, 0.9, 2.1 and
/// 4.5 s within `DIAL_BUDGET` (specs/02-connectivity.md, rule 19a step 3; proposed).
const PROBE_FIRST_GAP: Duration = Duration::from_millis(300);

/// Most probes one race sends; the budget ends the race before a sixth.
const PROBE_MAX: usize = 5;

/// A dial waiting for a relay registration.
#[derive(Debug)]
pub(super) struct RegWait {
    id: CallId,
    peer: NodeId,
    relay: SocketAddr,
    /// The id the peer's address holds; another id fails the wait (rule 23).
    want: Option<NodeId>,
    until: Duration,
    /// The dial took one use of an extra registration: it gives it back with its
    /// connection (step 7).
    held: bool,
    reuse: bool,
}

/// A relay probe of the dial rule on the node's socket (Relay rule 29; rule 9).
#[derive(Debug)]
pub(super) struct RelayProbe {
    id: CallId,
    at: SocketAddr,
    nonces: Vec<[u8; 16]>,
    next: Duration,
    gap: Duration,
    until: Duration,
}

impl RelayProbe {
    fn deadline(&self) -> Duration {
        if self.nonces.len() < PROBE_MAX {
            self.next.min(self.until)
        } else {
            self.until
        }
    }
}

impl Node {
    pub(super) fn relay_command(&mut self, at: Instant, id: CallId, cmd: Cmd) {
        let done = Value::Done(Ok(()));
        match cmd {
            Cmd::DialRelay { peer, via, limit } => {
                match via {
                    Some(v) => self.peer_relays.insert(peer, v),
                    None => self.peer_relays.remove(&peer),
                };
                self.wait_relay(at, id, peer, via, limit, false);
            }
            Cmd::Probe { at: to, limit } => self.start_probe(at, id, to, limit),
            Cmd::SetHome { relay } => {
                if self.netcore.set_home(relay) {
                    tracing::info!(relay = %relay.addr(), "home relay set");
                }
                // The caller sees the new statuses once `set` returns (rule 19).
                self.publish_relays();
                self.reply_value(id, done);
            }
            Cmd::AddPeerRelay {
                peer,
                addr,
                relay_id,
            } => {
                self.peer_relays.insert(peer, (addr, relay_id));
                self.reply_value(id, done);
            }
            Cmd::PinOf { host } => {
                let pin = self.pins.get(&host).copied();
                self.reply_value(id, Value::Pin(pin));
            }
            Cmd::SetPin { host, pin } => {
                match pin {
                    Some(p) => self.pins.insert(host, p),
                    None => self.pins.remove(&host),
                };
                self.reply_value(id, done);
            }
            _ => {}
        }
    }

    fn reply_value(&mut self, id: CallId, value: Value) {
        self.out.push(Output::Reply { id, value });
    }

    /// Waits for the registration at `via` (taking one use of it), else at the home relay,
    /// at most `limit`; then dials `peer` through it (Connect sequence step 3).
    pub(super) fn wait_relay(
        &mut self,
        at: Instant,
        id: CallId,
        peer: NodeId,
        via: Option<(SocketAddr, NodeId)>,
        limit: Duration,
        reuse: bool,
    ) {
        let (relay, want, held) = match via {
            Some((addr, relay_id)) => {
                if self.netcore.acquire(addr, relay_id).is_err() {
                    let err = Err(TransportError::RelayIdMismatch);
                    return self.reply_value(id, Value::Conn(err));
                }
                (addr, Some(relay_id), true)
            }
            None => match self.netcore.home_addr() {
                Some(home) => (home, None, false),
                None => {
                    let err = Err(TransportError::Unreachable);
                    return self.reply_value(id, Value::Conn(err));
                }
            },
        };
        let now = at.saturating_duration_since(self.epoch);
        self.waits.push(RegWait {
            id,
            peer,
            relay,
            want,
            until: now.saturating_add(limit),
            held,
            reuse,
        });
        self.check_waits(at);
    }

    /// Dials each wait whose registration holds; fails each that cannot or ran out.
    pub(super) fn check_waits(&mut self, at: Instant) {
        let now = at.saturating_duration_since(self.epoch);
        for w in std::mem::take(&mut self.waits) {
            let result = match self.netcore.ready(w.relay) {
                Ready::Yes(id) if w.want.is_some_and(|want| id != Some(want)) => {
                    Err(TransportError::RelayIdMismatch)
                }
                Ready::Yes(_) => Ok(()),
                Ready::Failed(e) => Err(e),
                Ready::No if now >= w.until => Err(self.netcore.timed_out(w.relay)),
                Ready::No => {
                    self.waits.push(w);
                    continue;
                }
            };
            match result {
                Ok(()) => self.dial_via(at, &w),
                Err(e) => {
                    tracing::debug!(peer = ?w.peer, code = e.code(), "relay not registered: dial fails");
                    self.unhold(w.held.then_some(w.relay));
                    self.reply_value(w.id, Value::Conn(Err(e)));
                }
            }
        }
    }

    /// The registration holds: route `w.peer` through it and dial its virtual address.
    fn dial_via(&mut self, at: Instant, w: &RegWait) {
        let held = w.held.then_some(w.relay);
        let Some(vaddr) = self.vaddrs.addr_of(w.peer) else {
            self.unhold(held);
            let err = Err(TransportError::Unreachable);
            return self.reply_value(w.id, Value::Conn(err));
        };
        let now = at.saturating_duration_since(self.epoch);
        self.netcore.route(now, w.peer, w.relay);
        match self.dial(at, w.id, w.peer, vaddr, w.reuse) {
            Some(key) => self.hold(key, held),
            None => self.unhold(held),
        }
    }

    fn hold(&mut self, key: ConnKey, held: Option<SocketAddr>) {
        if let Some(c) = self.conns.get_mut(&key) {
            c.held = held;
        }
    }

    /// Gives back a use of an extra registration (step 7).
    pub(super) fn unhold(&mut self, held: Option<SocketAddr>) {
        if let Some(addr) = held {
            self.netcore.release(addr);
        }
    }

    fn start_probe(&mut self, at: Instant, id: CallId, to: SocketAddr, limit: Duration) {
        let now = at.saturating_duration_since(self.epoch);
        self.probes.push(RelayProbe {
            id,
            at: to,
            nonces: Vec::with_capacity(PROBE_MAX),
            next: now,
            gap: PROBE_FIRST_GAP,
            until: now.saturating_add(limit),
        });
        self.drive_probes(now);
    }

    /// Sends due probes; answers probes whose time ran out.
    pub(super) fn drive_probes(&mut self, now: Duration) {
        let wall_secs = self.wall_ms / 1000;
        for mut p in std::mem::take(&mut self.probes) {
            if now >= p.until {
                self.reply_value(p.id, Value::Probe(None));
                continue;
            }
            if now >= p.next && p.nonces.len() < PROBE_MAX {
                match self.netcore.nonce() {
                    Some(nonce) => {
                        p.nonces.push(nonce);
                        let mut bytes = Vec::new();
                        encode_probe(nonce, wall_secs, &mut bytes);
                        self.relay_out
                            .push_back(super::Transmit { to: p.at, bytes });
                    }
                    None => tracing::error!("os rng failed: relay probe skipped"),
                }
                p.next = now.saturating_add(p.gap);
                p.gap = p.gap.saturating_mul(2);
            }
            self.probes.push(p);
        }
    }

    /// The caller dropped a probe or a registration wait (a lost race leg): it stops at
    /// once and answers, so the owner forgets its reply sender (rule 19a step 4).
    pub(super) fn cancelled(&mut self, call: CallId) {
        if let Some(i) = self.probes.iter().position(|p| p.id == call) {
            self.probes.swap_remove(i);
            self.reply_value(call, Value::Probe(None));
        }
        if let Some(i) = self.waits.iter().position(|w| w.id == call) {
            let w = self.waits.swap_remove(i);
            self.unhold(w.held.then_some(w.relay));
            self.reply_value(call, Value::Conn(Err(TransportError::Closed)));
        }
    }

    /// Rule 9: a `COOKIE` from a probed `ip:port` with the nonce of one of its probes
    /// answers that probe. Returns true when it did.
    pub(super) fn probe_answered(&mut self, from: SocketAddr, bytes: &[u8]) -> bool {
        let found = self.probes.iter().enumerate().find_map(|(i, p)| {
            let ok = same_endpoint(p.at, from);
            ok.then(|| probe_answer(bytes, &p.nonces))
                .flatten()
                .map(|a| (i, a))
        });
        let Some((i, answer)) = found else {
            return false;
        };
        let p = self.probes.swap_remove(i);
        self.reply_value(p.id, Value::Probe(Some(answer)));
        true
    }

    /// The earliest wait or probe deadline.
    pub(super) fn relay_deadline(&self) -> Option<Duration> {
        let waits = self.waits.iter().map(|w| w.until);
        let probes = self.probes.iter().map(RelayProbe::deadline);
        waits.chain(probes).min()
    }

    /// A drain fails every wait and probe (rule 22).
    pub(super) fn drop_relay_waits(&mut self) {
        for w in std::mem::take(&mut self.waits) {
            self.unhold(w.held.then_some(w.relay));
            self.reply_value(w.id, Value::Conn(Err(TransportError::Closed)));
        }
        for p in std::mem::take(&mut self.probes) {
            self.reply_value(p.id, Value::Probe(None));
        }
    }

    /// Publishes the statuses when they changed (rule 19).
    pub(super) fn publish_relays(&mut self) {
        let now = self.netcore.statuses();
        if now != self.relays_shown {
            self.relays_shown.clone_from(&now);
            self.out.push(Output::Relays(now));
        }
    }
}
