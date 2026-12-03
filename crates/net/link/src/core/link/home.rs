//! The deck's relay test: a `KEEPALIVE` at once, or a `REGISTER` while unregistered, and
//! the RTT of the answer (specs/02-connectivity.md, rule 28; 15-link.md › Handle).

use super::{CallId, LinkCore, LinkOutput, LinkReply};
use crate::core::relay::{Registration, RelayStatus, RelayTestError};
use crate::core::same_endpoint;
use lattice_relay_proto::ClientEvent;
use std::net::SocketAddr;
use std::time::Duration;

/// A relay test with no answer this long fails `relay.timeout` (specs/02-connectivity.md,
/// rule 28; proposed).
pub(super) const RELAY_TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// One relay test waiting for the home relay's answer.
#[derive(Debug)]
pub(super) struct HomeTest {
    call: CallId,
    sent: Duration,
    pub(super) until: Duration,
}

impl LinkCore {
    /// [`super::LinkCall::TestHome`]: relay `none` and a stopped registration fail at once;
    /// otherwise a `KEEPALIVE` goes now, or a `REGISTER` while unregistered, and the next
    /// answer of the home relay ends the test.
    pub(super) fn test_home(&mut self, now: Duration, call: CallId) {
        let Some(home) = self.regs.home() else {
            return self.tested(call, Err(RelayTestError::NoHome));
        };
        if let Some(Registration::Failed(e)) = self.home_status().map(|s| s.registration()) {
            return self.tested(call, Err(RelayTestError::Stopped(e)));
        }
        match self.regs.keepalive_now(now, home) {
            Some(keepalive) => self.transmits.push_back(keepalive),
            None => {
                self.regs.register_now(now, home);
                self.drive_regs(now);
            }
        }
        self.home_tests.push(HomeTest {
            call,
            sent: now,
            until: now.saturating_add(RELAY_TEST_TIMEOUT),
        });
    }

    /// A registration's `event` from `relay`: the home relay's `PONG` or `REG_OK` answers
    /// every pending test; its stop fails them with its code.
    pub(super) fn home_heard(&mut self, now: Duration, relay: SocketAddr, event: &ClientEvent) {
        if self.home_tests.is_empty() || !self.regs.home().is_some_and(|h| same_endpoint(h, relay))
        {
            return;
        }
        let answer = |sent: Duration| -> Option<Result<Duration, RelayTestError>> {
            match event {
                ClientEvent::Registered { .. }
                | ClientEvent::Pong
                | ClientEvent::AddrChanged { .. } => Some(Ok(now.saturating_sub(sent))),
                _ => None,
            }
        };
        let stopped = match self.home_status().map(|s| s.registration()) {
            Some(Registration::Failed(e)) => Some(Err(RelayTestError::Stopped(e))),
            _ => None,
        };
        for test in std::mem::take(&mut self.home_tests) {
            match stopped.or_else(|| answer(test.sent)) {
                Some(result) => self.tested(test.call, result),
                None => self.home_tests.push(test),
            }
        }
    }

    /// The home relay changed from `old`: relay `none` fails the pending tests with
    /// `link.no_home`, another relay with `relay.timeout`, since the tested relay can no
    /// longer answer them (rule 28). A new id at the same address keeps them: the new
    /// registration's `REG_OK` answers them.
    pub(super) fn home_moved(&mut self, old: Option<SocketAddr>) {
        let error = match self.regs.home() {
            None => RelayTestError::NoHome,
            Some(new) if old.is_some_and(|o| same_endpoint(o, new)) => return,
            Some(_) => RelayTestError::Timeout,
        };
        for test in std::mem::take(&mut self.home_tests) {
            self.tested(test.call, Err(error));
        }
    }

    /// Fails the tests past [`RELAY_TEST_TIMEOUT`] with `relay.timeout`.
    pub(super) fn expire_home_tests(&mut self, now: Duration) {
        for test in std::mem::take(&mut self.home_tests) {
            if now >= test.until {
                self.tested(test.call, Err(RelayTestError::Timeout));
            } else {
                self.home_tests.push(test);
            }
        }
    }

    fn home_status(&self) -> Option<RelayStatus> {
        self.regs.statuses().into_iter().find(RelayStatus::is_home)
    }

    fn tested(&mut self, call: CallId, result: Result<Duration, RelayTestError>) {
        let reply = LinkReply::Tested(result);
        self.outputs.push_back(LinkOutput::Reply { call, reply });
    }
}
