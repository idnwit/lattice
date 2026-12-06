//! The client's answers to the relay's `REG_OK`, `COOKIE` and `PONG` (01-transport.md,
//! Relay rules 15, 16, 22, 30).

use super::{ClientEvent, KEEPALIVE_INTERVAL, RTT_SAMPLE_MAX, RelayClient, State};
use crate::codec::{ObservedAddr, Token};
use std::time::Duration;

impl RelayClient {
    /// Rule 15: only the `REG_OK` of one of the last two `REGISTER`s. The older one installs
    /// its token and keeps the retries; the newer one replaces the token and ends them..
    pub(super) fn on_reg_ok(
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

    /// Rule 22: a `COOKIE` for the last `REGISTER`. It is kept, and a `REGISTER` with it is
    /// due now. Any other nonce is ignored.
    pub(super) fn on_cookie(
        &mut self,
        now: Duration,
        cookie: [u8; 16],
        nonce: [u8; 16],
    ) -> Option<ClientEvent> {
        if self.nonces[0] != Some(nonce) {
            return None;
        }
        self.cookie = cookie;
        self.register_now(now);
        Some(ClientEvent::RegisterDue)
    }

    /// Rule 16: a `PONG` with a new observed address makes the registration suspect,
    /// unless it retries already. The relay never moves a binding on `KEEPALIVE`.
    pub(super) fn on_pong(&mut self, now: Duration, seen: ObservedAddr) -> Option<ClientEvent> {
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
}
