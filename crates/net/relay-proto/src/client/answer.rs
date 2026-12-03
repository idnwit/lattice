//! The client's answers to the relay's `REG_OK`, `COOKIE` and `PONG` (01-transport.md,
//! Relay rules 15, 16, 22, 24–28, 30).

use super::{
    ClientEvent, ID_MISMATCH_LIMIT, IdError, KEEPALIVE_INTERVAL, RTT_SAMPLE_MAX, RelayClient, State,
};
use crate::codec::{ObservedAddr, Token};
use lattice_key::NodeId;
use std::time::Duration;

impl RelayClient {
    /// Rule 15: only the `REG_OK` of one of the last two `REGISTER`s. The older one installs
    /// its token and keeps the retries; the newer one replaces the token and ends them. Both
    /// reset the mismatch count (rule 28).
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
    pub(super) fn on_cookie(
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

    pub(super) fn stop(&mut self, error: IdError) -> ClientEvent {
        self.state = State::Stopped(error);
        self.nonces = [None; 2];
        ClientEvent::Stopped(error)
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
