//! `Test relay` (02-connectivity.md, rule 28). Sans-IO: the deck starts a test, the link
//! answers with the RTT or a failure code, and the deck stamps the wall-clock time.

use std::time::Duration;

use super::{Mark, RttLevel, StatusRow, Tone};
use crate::status::Status;

/// The `Test relay` state and its last result. The result row stays until the next test.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RelayTest {
    /// No test ran yet.
    #[default]
    Idle,
    /// A test runs: no result row.
    Running,
    /// The relay answered after `rtt`, at the wall-clock time `at` (`10:14:02`).
    Ok {
        /// The round trip of the test.
        rtt: Duration,
        /// When it ended, as the deck shows it.
        at: String,
    },
    /// The test failed with `code` at `at`.
    Failed {
        /// The failure code (`relay.timeout`).
        code: String,
        /// When it ended, as the deck shows it.
        at: String,
    },
}

impl RelayTest {
    /// Starts a test; `false` while one runs (the button is disabled meanwhile).
    pub fn start(&mut self) -> bool {
        if self.running() {
            return false;
        }
        *self = Self::Running;
        true
    }

    /// The running test ended with `result` at `at`. Ignored when no test runs.
    pub fn finish(&mut self, result: Result<Duration, String>, at: String) {
        if !self.running() {
            return;
        }
        *self = match result {
            Ok(rtt) => Self::Ok { rtt, at },
            Err(code) => Self::Failed { code, at },
        };
    }

    /// Whether a test runs.
    pub(crate) fn running(&self) -> bool {
        *self == Self::Running
    }

    /// The `Test relay` result row, when there is a result.
    pub(super) fn row(&self) -> Option<StatusRow> {
        let (mark, text, at) = match self {
            Self::Idle | Self::Running => return None,
            Self::Ok { rtt, at } => (
                Mark::Rtt(RttLevel::of(*rtt)),
                format!("relay ok · {}ms", rtt.as_millis()),
                at,
            ),
            Self::Failed { code, at } => {
                (Mark::State(Status::Error), format!("failed · {code}"), at)
            }
        };
        Some(StatusRow::new("Test relay", Some(mark), text, Tone::Normal).meta(format!("at {at}")))
    }
}
