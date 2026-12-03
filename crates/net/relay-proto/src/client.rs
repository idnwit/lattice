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

/// Re-register when no `REG_OK` or `PONG` came for this long (01, Relay rule 13).
pub const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// First wait after a `REGISTER`; doubles per unanswered one up to [`REGISTER_RETRY`]
/// (Relay rule 13; 10-netcore.md, rule 14; proposed).
pub const REGISTER_FAST: Duration = Duration::from_secs(1);
/// Longest wait between unanswered `REGISTER`s (Relay rule 13).
pub const REGISTER_RETRY: Duration = Duration::from_secs(5);
/// A `PONG` later than this after its `KEEPALIVE` gives no RTT sample (01-transport.md,
/// Relay rule 30; specs/02-connectivity.md, rule 26; proposed).
pub const RTT_SAMPLE_MAX: Duration = Duration::from_secs(5);

/// Registration FSM for one relay. Never stops registering (01, Paths rule 4), except on a
/// relay id error (Relay rules 26 and 28). It owns the registration's one retry timer.
///
/// Driver loop: on each deadline call [`RelayClient::poll_register`] (then
/// [`RelayClient::register`] when it says so) and [`RelayClient::poll_keepalive`]. On a
/// network change, a wake, a send failure or a dead path, call [`RelayClient::suspect`].
#[derive(Debug)]
pub struct RelayClient {
    /// The pin, or the id in a peer's address. `None` until a `COOKIE` brings one (rule 26).
    expected: Option<NodeId>,
    state: State,
    /// Nonces of the last two `REGISTER`s, newest first. A `REG_OK` for either counts; a
    /// `COOKIE` only for the newest (rules 15, 22; 10-netcore.md, rule 13).
    nonces: [Option<[u8; 16]>; 2],
    /// Cookie for the next `REGISTER`; all-zero until the relay sends one (rules 18, 22),
    /// and while no id is expected (rule 25).
    cookie: [u8; 16],
    /// `COOKIE`s with another relay id since the last `REG_OK` (rule 28).
    mismatches: u8,
    /// The wait after the next due `REGISTER`: [`REGISTER_FAST`], doubling up to
    /// [`REGISTER_RETRY`]. [`RelayClient::suspect`] restarts it.
    wait: Duration,
    /// When the last `KEEPALIVE` went out, until the next `PONG` (Relay rule 30).
    keepalive_at: Option<Duration>,
    /// The latest relay RTT sample (Relay rule 30).
    rtt: Option<Duration>,
    /// When the last `PONG` or accepted `REG_OK` came (Relay rule 30).
    last_ack: Option<Duration>,
}

#[derive(Debug, Clone, Copy)]
enum State {
    /// No token. `retry_at`: when the next `REGISTER` is due.
    Unregistered { retry_at: Duration },
    /// `REG_OK` arrived.
    Registered {
        token: Token,
        observed: ObservedAddr,
        next_keepalive: Duration,
        last_heard: Duration,
        /// Suspect: the next `REGISTER` is due then. The token stays until the matching
        /// `REG_OK` (10-netcore.md, rule 4).
        retry_at: Option<Duration>,
    },
    /// A relay id error: nothing is sent any more.
    Stopped(IdError),
}

impl RelayClient {
    /// A client for a relay whose key is `expected`: the pin or the id in a peer's address.
    /// `None` learns the id from the first `COOKIE` (Relay rules 25–26). Starts
    /// unregistered, with a `REGISTER` due at once.
    pub fn new(expected: Option<NodeId>) -> Self {
        Self {
            expected,
            state: State::Unregistered {
                retry_at: Duration::ZERO,
            },
            nonces: [None; 2],
            cookie: [0; 16],
            mismatches: 0,
            wait: REGISTER_FAST,
            keepalive_at: None,
            rtt: None,
            last_ack: None,
        }
    }

    /// The latest relay RTT sample: a `KEEPALIVE` to the next `PONG` within
    /// [`RTT_SAMPLE_MAX`] (Relay rule 30). `None` before the first.
    pub fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    /// When the last `PONG` or accepted `REG_OK` came, on the driver's clock (Relay
    /// rule 30). `None` before the first.
    pub fn last_ack(&self) -> Option<Duration> {
        self.last_ack
    }

    /// Writes a `KEEPALIVE` into `out` now, while registered, whatever the schedule
    /// (`Test relay`; Relay rule 30). The schedule stays. Returns true when written.
    pub fn keepalive_now(&mut self, now: Duration, out: &mut Vec<u8>) -> bool {
        self.check_silence(now);
        let State::Registered { token, .. } = self.state else {
            return false;
        };
        encode(&RelayMsg::Keepalive { token }, out);
        self.keepalive_at = Some(now);
        true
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

    /// Our public address as the relay saw it in the last `REG_OK`, while registered.
    pub fn observed(&self) -> Option<ObservedAddr> {
        match self.state {
            State::Registered { observed, .. } => Some(observed),
            State::Unregistered { .. } | State::Stopped(_) => None,
        }
    }

    /// Builds a signed `REGISTER`. `nonce` and `ts` (UNIX seconds) come from the driver.
    /// A `REG_OK` echoing this `nonce` or the one before is accepted afterwards (rule 15).
    ///
    /// Without an expected id it signs over an all-zero `relay_id` and sends an all-zero
    /// cookie, so the relay answers `COOKIE` before it checks the signature (rule 25).
    pub fn register(&mut self, key: &NodeKey, nonce: [u8; 16], ts: u64, out: &mut Vec<u8>) {
        self.nonces = [Some(nonce), self.nonces[0]];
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

    /// True when a `REGISTER` is due now. Schedules the next one after the current wait,
    /// and doubles the wait up to [`REGISTER_RETRY`]. Never after a stop.
    pub fn poll_register(&mut self, now: Duration) -> bool {
        self.check_silence(now);
        let next = now.saturating_add(self.wait);
        let due = match &mut self.state {
            State::Unregistered { retry_at } if now >= *retry_at => {
                *retry_at = next;
                true
            }
            State::Registered {
                retry_at: retry @ Some(_),
                ..
            } if retry.is_some_and(|at| now >= at) => {
                *retry = Some(next);
                true
            }
            State::Unregistered { .. } | State::Registered { .. } | State::Stopped(_) => false,
        };
        if due {
            self.wait = self.wait.saturating_mul(2).min(REGISTER_RETRY);
        }
        due
    }

    /// The registration may be dead: a network change, a wake, a local send failure, or a
    /// dead relay path (10-netcore.md, rules 11, 13, 18). A `REGISTER` is due now, and the
    /// waits restart at [`REGISTER_FAST`]. The token stays until the matching `REG_OK`.
    /// Never after a stop.
    pub fn suspect(&mut self, now: Duration) {
        match &mut self.state {
            State::Unregistered { retry_at } => *retry_at = now,
            State::Registered { retry_at, .. } => *retry_at = Some(now),
            State::Stopped(_) => return,
        }
        self.wait = REGISTER_FAST;
    }

    /// True while `REGISTER`s go out until a `REG_OK`: unregistered, or suspect.
    pub fn retrying(&self) -> bool {
        match self.state {
            State::Unregistered { .. } => true,
            State::Registered { retry_at, .. } => retry_at.is_some(),
            State::Stopped(_) => false,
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
            RelayMsg::Register { .. } | RelayMsg::Keepalive { .. } | RelayMsg::Send { .. } => None,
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
            State::Unregistered { retry_at } => retry_at,
            State::Registered {
                next_keepalive,
                last_heard,
                retry_at,
                ..
            } => {
                let due = next_keepalive.min(last_heard.saturating_add(SILENCE_LIMIT));
                retry_at.map_or(due, |at| due.min(at))
            }
            State::Stopped(_) => return None,
        })
    }

    /// Rule 15: only the `REG_OK` of one of the last two `REGISTER`s. The older one installs
    /// its token and keeps the retries; the newer one replaces the token and ends them. Both
    /// reset the mismatch count (rule 28).
    fn on_reg_ok(
        &mut self,
        now: Duration,
        token: Token,
        observed: ObservedAddr,
        nonce: [u8; 16],
    ) -> Option<ClientEvent> {
        // Only the newest ends the retries: its `REGISTER` may still move the binding.
        let retry_at = match self.nonces {
            [Some(last), _] if last == nonce => {
                self.nonces = [None; 2];
                None
            }
            [_, Some(prev)] if prev == nonce => {
                self.nonces[1] = None;
                self.next_deadline_of_retry()
            }
            _ => return None,
        };
        self.mismatches = 0;
        self.last_ack = Some(now);
        self.state = State::Registered {
            token,
            observed,
            next_keepalive: now.saturating_add(KEEPALIVE_INTERVAL),
            last_heard: now,
            retry_at,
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
        if self.nonces[0] != Some(nonce) {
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

    /// Makes the next `REGISTER` due at `now`, registered or not. The wait stays.
    fn register_now(&mut self, now: Duration) {
        match &mut self.state {
            State::Unregistered { retry_at } => *retry_at = now,
            State::Registered { retry_at, .. } => *retry_at = Some(now),
            State::Stopped(_) => {}
        }
    }

    /// When the next retry is due, while retrying.
    fn next_deadline_of_retry(&self) -> Option<Duration> {
        match self.state {
            State::Unregistered { retry_at } => Some(retry_at),
            State::Registered { retry_at, .. } => retry_at,
            State::Stopped(_) => None,
        }
    }

    fn stop(&mut self, error: IdError) -> ClientEvent {
        self.state = State::Stopped(error);
        self.nonces = [None; 2];
        ClientEvent::Stopped(error)
    }

    /// Rule 16: a `PONG` with a new observed address makes the registration suspect,
    /// unless it retries already. The relay never moves a binding on `KEEPALIVE`.
    fn on_pong(&mut self, now: Duration, seen: ObservedAddr) -> Option<ClientEvent> {
        let State::Registered {
            observed,
            last_heard,
            ..
        } = &mut self.state
        else {
            return None;
        };
        *last_heard = now;
        self.last_ack = Some(now);
        // Relay rule 30: the first `PONG` after a `KEEPALIVE`, in time, is a sample.
        if let Some(sent) = self.keepalive_at.take() {
            let rtt = now.saturating_sub(sent);
            if rtt <= RTT_SAMPLE_MAX {
                self.rtt = Some(rtt);
            }
        }
        if *observed == seen {
            return Some(ClientEvent::Pong);
        }
        if !self.retrying() {
            self.suspect(now);
        }
        Some(ClientEvent::AddrChanged { observed: seen })
    }

    /// Drops the token after [`SILENCE_LIMIT`] without `REG_OK` or `PONG`, and registers
    /// again at once (rule 13).
    fn check_silence(&mut self, now: Duration) {
        if let State::Registered { last_heard, .. } = self.state
            && now >= last_heard.saturating_add(SILENCE_LIMIT)
        {
            self.state = State::Unregistered { retry_at: now };
            self.wait = REGISTER_FAST;
        }
    }
}

#[cfg(test)]
mod tests;
