//! Client side of the relay: registration, keepalive, `SEND` / `RECV`.

use crate::codec::{ObservedAddr, RECV_HEADER_LEN, RelayMsg, Token, decode, encode};
use crate::engine::register_signed;
use lattice_key::{NodeId, NodeKey};
use std::time::Duration;

mod answer;
mod event;
pub use event::ClientEvent;

/// Keepalive period. Many home NATs drop UDP mappings after ~30 s (01, Relay rule 3).
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(25);

/// Re-register when no `REG_OK` or `PONG` came for this long (01, Relay rule 13).
pub const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// First wait after a `REGISTER`; doubles per unanswered one up to [`REGISTER_RETRY`]
/// (Relay rule 13; 10-netcore.md, rule 14; proposed).
pub const REGISTER_FAST: Duration = Duration::from_secs(1);
/// Longest wait between unanswered `REGISTER`s (Relay rule 13).
pub const REGISTER_RETRY: Duration = Duration::from_secs(5);
/// A `PONG` later than this after its `KEEPALIVE` gives no RTT sample (01-transport.md,
/// Relay rule 30; specs/core/01-connectivity.md, rule 26; proposed).
pub const RTT_SAMPLE_MAX: Duration = Duration::from_secs(5);

/// Registration FSM for one relay. Never stops registering (01, Paths rule 4). It owns the
/// registration's one retry timer.
///
/// Driver loop: on each deadline call [`RelayClient::poll_register`] (then
/// [`RelayClient::register`] when it says so) and [`RelayClient::poll_keepalive`]. On a
/// network change, a wake, a send failure or a dead path, call [`RelayClient::suspect`].
#[derive(Debug)]
pub struct RelayClient {
    state: State,
    /// Nonces of the last two `REGISTER`s, newest first. A `REG_OK` for either counts; a
    /// `COOKIE` only for the newest (rules 15, 22; 10-netcore.md, rule 13).
    nonces: [Option<[u8; 16]>; 2],
    /// Cookie for the next `REGISTER`; all-zero until the relay sends one (rules 18, 22, 25).
    cookie: [u8; 16],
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
}

impl Default for RelayClient {
    fn default() -> Self {
        Self::new()
    }
}

impl RelayClient {
    /// A client for one relay. Starts unregistered, with a `REGISTER` due at once.
    pub fn new() -> Self {
        Self {
            state: State::Unregistered {
                retry_at: Duration::ZERO,
            },
            nonces: [None; 2],
            cookie: [0; 16],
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

    /// Our public address as the relay saw it in the last `REG_OK`, while registered.
    pub fn observed(&self) -> Option<ObservedAddr> {
        match self.state {
            State::Registered { observed, .. } => Some(observed),
            State::Unregistered { .. } => None,
        }
    }

    /// Builds a signed `REGISTER`. `nonce` and `ts` (UNIX seconds) come from the driver.
    /// A `REG_OK` echoing this `nonce` or the one before is accepted afterwards (rule 15).
    ///
    /// The signature is by the node key over `nonce || ts || cookie` (rule 27; D65). Without a
    /// cookie it sends the all-zero one, so the relay answers `COOKIE` first (rule 25).
    pub fn register(&mut self, key: &NodeKey, nonce: [u8; 16], ts: u64, out: &mut Vec<u8>) {
        self.nonces = [Some(nonce), self.nonces[0]];
        let cookie = self.cookie;
        let sig = key.sign(&register_signed(nonce, ts, cookie));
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
            State::Unregistered { .. } | State::Registered { .. } => false,
        };
        if due {
            self.wait = self.wait.saturating_mul(2).min(REGISTER_RETRY);
        }
        due
    }

    /// The registration may be dead: a network change, a wake, a local send failure, or a
    /// dead relay path (10-netcore.md, rules 11, 13, 18). A `REGISTER` is due now, and the
    /// waits restart at [`REGISTER_FAST`]. The token stays until the matching `REG_OK`.
    pub fn suspect(&mut self, now: Duration) {
        match &mut self.state {
            State::Unregistered { retry_at } => *retry_at = now,
            State::Registered { retry_at, .. } => *retry_at = Some(now),
        }
        self.wait = REGISTER_FAST;
    }

    /// True while `REGISTER`s go out until a `REG_OK`: unregistered, or suspect.
    pub fn retrying(&self) -> bool {
        match self.state {
            State::Unregistered { .. } => true,
            State::Registered { retry_at, .. } => retry_at.is_some(),
        }
    }

    /// Handles a relay datagram from the relay address. Bad datagrams are dropped silently.
    pub fn on_datagram(&mut self, now: Duration, bytes: &[u8]) -> Option<ClientEvent> {
        match decode(bytes).ok()? {
            RelayMsg::RegOk {
                token,
                observed,
                nonce,
                ..
            } => self.on_reg_ok(now, token, observed, nonce),
            RelayMsg::Pong { observed: seen } => self.on_pong(now, seen),
            RelayMsg::Cookie { cookie, nonce } => self.on_cookie(now, cookie, nonce),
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
    pub fn next_deadline(&self) -> Duration {
        match self.state {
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
        }
    }

    /// Makes the next `REGISTER` due at `now`, registered or not. The wait stays.
    fn register_now(&mut self, now: Duration) {
        match &mut self.state {
            State::Unregistered { retry_at } => *retry_at = now,
            State::Registered { retry_at, .. } => *retry_at = Some(now),
        }
    }

    /// When the next retry is due, while retrying.
    fn next_deadline_of_retry(&self) -> Option<Duration> {
        match self.state {
            State::Unregistered { retry_at } => Some(retry_at),
            State::Registered { retry_at, .. } => retry_at,
        }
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
