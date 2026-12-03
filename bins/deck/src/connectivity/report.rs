//! Pure conversions for the connectivity owner: a link home status as a tracker report, and
//! the `Test relay` result stamp.

use std::time::Duration;

use lattice_deck_core::HomeReport;
use lattice_link::{Registration, RelayStatus};

/// Seconds in a day, for the `at 10:14:02` stamp.
const DAY_SECS: u64 = 86_400;

/// The tracker report of one home status: report, RTT sample, and whether it carries an
/// answer newer than `last_ack` (rule 25, Last keepalive).
pub(crate) fn home_report(
    status: &RelayStatus,
    last_ack: Option<Duration>,
) -> (HomeReport, Option<Duration>, bool) {
    let report = match status.registration() {
        Registration::Registering => HomeReport::Registering,
        Registration::Registered { .. } => HomeReport::Registered,
        Registration::Failed(e) => HomeReport::Failed(e.code()),
    };
    let acked = status.last_ack().is_some() && status.last_ack() != last_ack;
    (report, status.rtt(), acked)
}

/// `10:14:02`: the time of day of `since_epoch`, UTC.
///
/// TBD: rule 28 shows the result time; local time needs a time-zone source the deck does
/// not have. Is UTC right, or which crate gives local time?
pub(crate) fn clock(since_epoch: Duration) -> String {
    let secs = since_epoch.as_secs() % DAY_SECS;
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}
