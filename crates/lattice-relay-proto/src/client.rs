//! Client side of the relay: registration, keepalive, `SEND` / `RECV`.

use crate::codec::{ObservedAddr, RECV_HEADER_LEN, RelayMsg, Token, decode, encode};
use crate::engine::register_signed;
use lattice_key::{NodeId, NodeKey};
use std::time::Duration;

mod event;
pub use event::{ClientEvent, IdError};

/// Keepalive period. Many home NATs drop UDP mappings after ~30 s (01, Relay rule 3).
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);

/// Consecutive `REGISTER` attempts that bring only mismatched relay ids before the client
/// stops (01-transport.md, Relay rule 28; proposed). A `REG_OK` resets the count.
pub const ID_MISMATCH_LIMIT: u8 = 3;
/// A `PONG` later than this after its `KEEPALIVE` gives no RTT sample
/// (specs/02-connectivity.md, rule 26; proposed).
pub(crate) const RTT_SAMPLE_LIMIT: Duration = Duration::from_secs(5);

/// Re-register when no `REG_OK` or `PONG` came for this long (01, Relay rule 13).
pub const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// Unregistered: send `REGISTER` this often until `REG_OK` (rule 13).
pub const REGISTER_RETRY: Duration = Duration::from_secs(5);

/// Registration FSM for one relay. Never stops registering (01, Paths rule 4), except on a
/// relay id error (Relay rules 26 and 28).
///
/// Driver loop: on each deadline call [`RelayClient::poll_register`] (then
/// [`RelayClient::register`] when it says so) and [`RelayClient::poll_keepalive`].
#[derive(Debug)]
pub struct RelayClient {
    /// The pin, or the id in a peer's address. `None` until a `COOKIE` brings one (rule 26).
    expected: Option<NodeId>,
    state: State,
    /// Nonce of the last `REGISTER` built; only its `REG_OK` is accepted (rule 15).
    pending: Option<[u8; 16]>,
    /// Cookie for the next `REGISTER`; all-zero until the relay sends one (rules 18, 22),
    /// and while no id is expected (rule 25).
    cookie: [u8; 16],
    /// `COOKIE`s with another relay id since the last `REG_OK` (rule 28).
    mismatches: u8,
    /// When the last `KEEPALIVE` went out, until its `PONG` (specs/02, rule 26).
    keepalive_at: Option<Duration>,
    /// Latest relay RTT sample.
    rtt: Option<Duration>,
}

#[derive(Debug, Clone, Copy)]
enum State {
    /// No token. `retry_at`: when the next `REGISTER` is due (`None`: now).
    Unregistered { retry_at: Option<Duration> },
    /// `REG_OK` arrived.
    Registered {
        token: Token,
        observed: ObservedAddr,
        next_keepalive: Duration,
        last_heard: Duration,
        /// A `PONG` showed a new address: the next `REGISTER` is due then (rule 16).
        /// The token stays until the matching `REG_OK`, so a spoofed `PONG` costs
        /// one extra `REGISTER` per [`REGISTER_RETRY`], never the registration.
        rebind_at: Option<Duration>,
    },
    /// A relay id error: nothing is sent any more.
    Stopped(IdError),
}

impl RelayClient {
    /// A client for a relay whose key is `expected`: the pin or the id in a peer's address.
    /// `None` learns and pins the id from the first `COOKIE` (Relay rules 25–26).
    /// Starts unregistered.
    pub fn new(expected: Option<NodeId>) -> Self {
        Self {
            expected,
            state: State::Unregistered { retry_at: None },
            pending: None,
            cookie: [0; 16],
            mismatches: 0,
            keepalive_at: None,
            rtt: None,
        }
    }

    /// True once `REG_OK` arrived, until [`SILENCE_LIMIT`] passes without a reply.
    pub fn is_registered(&self) -> bool {
        matches!(self.state, State::Registered { .. })
    }

    /// The relay id this client registers with: expected, or learned from a `COOKIE`.
    pub fn relay_id(&self) -> Option<NodeId> {
        self.expected
    }

    /// The relay id error that stopped this client, if any.
    pub fn stopped(&self) -> Option<IdError> {
        match self.state {
            State::Stopped(e) => Some(e),
            State::Unregistered { .. } | State::Registered { .. } => None,
        }
    }

    /// `COOKIE`s with another relay id since the last `REG_OK` (Relay rule 28).
    pub fn id_mismatches(&self) -> u8 {
        self.mismatches
    }

    /// The latest relay RTT: `KEEPALIVE` to its `PONG`, within 5 s (`RTT_SAMPLE_LIMIT`).
    pub fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    /// Our public address as the relay saw it in the last `REG_OK`, while registered.
    pub fn observed(&self) -> Option<ObservedAddr> {
        match self.state {
            State::Registered { observed, .. } => Some(observed),
            State::Unregistered { .. } | State::Stopped(_) => None,
        }
    }

    /// Builds a signed `REGISTER`. `nonce` and `ts` (UNIX seconds) come from the driver.
    /// Only the `REG_OK` echoing this `nonce` is accepted afterwards (rule 15).
    ///
    /// Without an expected id it signs over an all-zero `relay_id` and sends an all-zero
    /// cookie, so the relay answers `COOKIE` before it checks the signature (rule 25).
    pub fn register(&mut self, key: &NodeKey, nonce: [u8; 16], ts: u64, out: &mut Vec<u8>) {
        self.pending = Some(nonce);
        let (relay_id, cookie) = match self.expected {
            Some(id) => (*id.as_bytes(), self.cookie),
            None => ([0; 32], [0; 16]),
        };
        let sig = key.sign(&register_signed(&relay_id, nonce, ts, cookie));
        encode(
            &RelayMsg::Register {
                node_id: key.node_id(),
                nonce,
                ts,
                sig,
                cookie,
            },
            out,
        );
    }

    /// True when a `REGISTER` is due now; schedules the next retry. Never after a stop.
    pub fn poll_register(&mut self, now: Duration) -> bool {
        self.check_silence(now);
        let next = Some(now.saturating_add(REGISTER_RETRY));
        match &mut self.state {
            State::Unregistered { retry_at } if retry_at.is_none_or(|at| now >= at) => {
                *retry_at = next;
                true
            }
            State::Registered {
                rebind_at: rebind @ Some(_),
                ..
            } if rebind.is_some_and(|at| now >= at) => {
                *rebind = next;
                true
            }
            State::Unregistered { .. } | State::Registered { .. } | State::Stopped(_) => false,
        }
    }

    /// Handles a relay datagram from the relay address. Bad datagrams are dropped silently.
    pub fn on_datagram(&mut self, now: Duration, bytes: &[u8]) -> Option<ClientEvent> {
        if self.stopped().is_some() {
            return None;
        }
        match decode(bytes).ok()? {
            RelayMsg::RegOk {
                token,
                observed,
                nonce,
                ..
            } => self.on_reg_ok(now, token, observed, nonce),
            RelayMsg::Pong { observed: seen } => self.on_pong(now, seen),
            RelayMsg::Cookie {
                cookie,
                nonce,
                relay_id,
            } => self.on_cookie(now, cookie, nonce, relay_id),
            RelayMsg::Recv { src, .. } => Some(ClientEvent::Packet {
                src,
                packet: RECV_HEADER_LEN..bytes.len(),
            }),
            RelayMsg::PunchGo {
                peer, punch_nonce, ..
            } => Some(ClientEvent::PunchGo { peer, punch_nonce }),
            RelayMsg::Register { .. }
            | RelayMsg::Keepalive { .. }
            | RelayMsg::Send { .. }
            | RelayMsg::PunchReq { .. } => None,
        }
    }

    /// Writes a `KEEPALIVE` into `out` when due. Returns true when written.
    pub fn poll_keepalive(&mut self, now: Duration, out: &mut Vec<u8>) -> bool {
        self.check_silence(now);
        let State::Registered {
            token,
            next_keepalive,
            ..
        } = &mut self.state
        else {
            return false;
        };
        if now < *next_keepalive {
            return false;
        }
        *next_keepalive = now.saturating_add(KEEPALIVE_INTERVAL);
        encode(&RelayMsg::Keepalive { token: *token }, out);
        self.keepalive_at = Some(now);
        true
    }

    /// Writes a `KEEPALIVE` into `out` now, due or not: a stall probe (10-netcore.md,
    /// rule 10). Returns false, writing nothing, while unregistered.
    pub fn keepalive_now(&mut self, now: Duration, out: &mut Vec<u8>) -> bool {
        let State::Registered {
            token,
            next_keepalive,
            ..
        } = &mut self.state
        else {
            return false;
        };
        *next_keepalive = now.saturating_add(KEEPALIVE_INTERVAL);
        encode(&RelayMsg::Keepalive { token: *token }, out);
        self.keepalive_at = Some(now);
        true
    }

    /// Next time [`RelayClient::poll_keepalive`] must run, ignoring any `REGISTER` due:
    /// for a driver that sends `REGISTER`s on its own timer (10-netcore.md, rounds).
    /// `None` while unregistered or stopped.
    pub fn keepalive_deadline(&self) -> Option<Duration> {
        match self.state {
            State::Registered {
                next_keepalive,
                last_heard,
                ..
            } => Some(next_keepalive.min(last_heard.saturating_add(SILENCE_LIMIT))),
            State::Unregistered { .. } | State::Stopped(_) => None,
        }
    }

    /// Wraps a QUIC packet for `dst` in a `SEND`. `None` until registered.
    pub fn wrap_send(&self, dst: NodeId, packet: &[u8], out: &mut Vec<u8>) -> Option<()> {
        let State::Registered { token, .. } = self.state else {
            return None;
        };
        encode(&RelayMsg::Send { token, dst, packet }, out);
        Some(())
    }

    /// Next time [`RelayClient::poll_register`] or [`RelayClient::poll_keepalive`] must run.
    /// `None` once stopped.
    pub fn next_deadline(&self) -> Option<Duration> {
        Some(match self.state {
            State::Unregistered { retry_at } => retry_at.unwrap_or(Duration::ZERO),
            State::Registered {
                next_keepalive,
                last_heard,
                rebind_at,
                ..
            } => {
                let due = next_keepalive.min(last_heard.saturating_add(SILENCE_LIMIT));
                rebind_at.map_or(due, |at| due.min(at))
            }
            State::Stopped(_) => return None,
        })
    }

    /// Rule 15: only the `REG_OK` of the last `REGISTER`. It resets the mismatch count (rule 28).
    fn on_reg_ok(
        &mut self,
        now: Duration,
        token: Token,
        observed: ObservedAddr,
        nonce: [u8; 16],
    ) -> Option<ClientEvent> {
        if self.pending != Some(nonce) {
            return None;
        }
        self.pending = None;
        self.mismatches = 0;
        self.state = State::Registered {
            token,
            observed,
            next_keepalive: now.saturating_add(KEEPALIVE_INTERVAL),
            last_heard: now,
            rebind_at: None,
        };
        Some(ClientEvent::Registered { observed })
    }

    /// Rules 22 and 24–28: a `COOKIE` for the last `REGISTER`. The id is read only here,
    /// after the nonce matched.
    fn on_cookie(
        &mut self,
        now: Duration,
        cookie: [u8; 16],
        nonce: [u8; 16],
        relay_id: Option<NodeId>,
    ) -> Option<ClientEvent> {
        if self.pending != Some(nonce) {
            return None;
        }
        let event = match (self.expected, relay_id) {
            (None, None) => return Some(self.stop(IdError::Missing)),
            (None, Some(id)) => {
                self.expected = Some(id);
                ClientEvent::IdLearned { relay_id: id }
            }
            (Some(want), Some(id)) if want != id => {
                // Treated as spoofed: the cookie is not kept (rule 28).
                self.mismatches = self.mismatches.saturating_add(1);
                if self.mismatches >= ID_MISMATCH_LIMIT {
                    return Some(self.stop(IdError::Mismatched));
                }
                self.register_now(now);
                return Some(ClientEvent::RegisterDue);
            }
            // The expected id, or a relay from before rule 24 that sends none.
            (Some(_), _) => ClientEvent::RegisterDue,
        };
        self.cookie = cookie;
        self.register_now(now);
        Some(event)
    }

    /// Makes the next `REGISTER` due at `now`, registered or not.
    fn register_now(&mut self, now: Duration) {
        match &mut self.state {
            State::Unregistered { retry_at } => *retry_at = None,
            State::Registered { rebind_at, .. } => *rebind_at = Some(now),
            State::Stopped(_) => {}
        }
    }

    fn stop(&mut self, error: IdError) -> ClientEvent {
        self.state = State::Stopped(error);
        self.pending = None;
        ClientEvent::Stopped(error)
    }

    fn on_pong(&mut self, now: Duration, seen: ObservedAddr) -> Option<ClientEvent> {
        let State::Registered {
            observed,
            last_heard,
            rebind_at,
            ..
        } = &mut self.state
        else {
            return None;
        };
        *last_heard = now;
        if let Some(sent) = self.keepalive_at.take() {
            let rtt = now.saturating_sub(sent);
            if rtt <= RTT_SAMPLE_LIMIT {
                self.rtt = Some(rtt);
            }
        }
        if *observed == seen {
            return Some(ClientEvent::Pong);
        }
        // The relay never moves a binding on KEEPALIVE: re-register from the new address.
        if rebind_at.is_none() {
            *rebind_at = Some(now);
        }
        Some(ClientEvent::AddrChanged { observed: seen })
    }

    /// Drops the token after [`SILENCE_LIMIT`] without `REG_OK` or `PONG` (rule 13).
    fn check_silence(&mut self, now: Duration) {
        if let State::Registered { last_heard, .. } = self.state
            && now >= last_heard.saturating_add(SILENCE_LIMIT)
        {
            self.state = State::Unregistered { retry_at: None };
        }
    }
}

#[cfg(test)]
mod tests;
