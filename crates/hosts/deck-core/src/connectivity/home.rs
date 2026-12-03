//! The home registration as the Status block shows it (02-connectivity.md, rules 20a, 25,
//! 27). Sans-IO: the deck feeds the link's reports and its own clock.

use std::time::Duration;

use lattice_key::NodeId;
use lattice_sync_proto::HostPort;

use super::{Mark, REGISTER_TIMEOUT, StatusNotice, StatusRow, TIMEOUT_CODE, Tone};

/// The retry wait the timed-out row names: the relay client's `REGISTER_RETRY` (01-transport.md,
/// Relay rule 13; 02-connectivity.md, rule 25b).
const RETRY_TEXT: &str = "5 s";
use crate::settings::DeckRelay;
use crate::status::Status;

/// The home registration as the link reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HomeReport {
    /// No `REG_OK` yet, or the registration lapsed; the link retries.
    Registering,
    /// `REG_OK` arrived.
    Registered,
    /// Stopped for good on a relay id error: its stable code (rule 27).
    Failed(&'static str),
}

/// Follows the home relay and its registration: the live change of rule 20a and the
/// timeout of rule 27.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeTracker {
    relay: DeckRelay,
    /// The id the home relay registers with: the URL id, else its pin (10-settings.md,
    /// rule 29).
    id: Option<NodeId>,
    /// The previous home relay after a live change, until the new one registers.
    from: Option<HostPort>,
    /// When the current unregistered stretch began.
    since: Duration,
    report: HomeReport,
    rtt: Option<Duration>,
    /// When the last `PONG` or `REG_OK` came.
    acked: Option<Duration>,
}

impl HomeTracker {
    /// The home relay at start, registering with `id` (`DeckSettings::home_id`): registering
    /// since `now`.
    pub fn new(now: Duration, relay: DeckRelay, id: Option<NodeId>) -> Self {
        Self {
            relay,
            id,
            from: None,
            since: now,
            report: HomeReport::Registering,
            rtt: None,
            acked: None,
        }
    }

    /// The home relay.
    pub(crate) fn relay(&self) -> &DeckRelay {
        &self.relay
    }

    /// The resolved relay setting changed to `relay`, registering with `id`
    /// (`DeckSettings::home_id`; 10-settings.md, rule 29a). Another relay starts
    /// registering at once; the old one shows as `from` until then (rule 25). The same
    /// endpoint with the same id changes only the text: `udp://A` pinned to X and
    /// `udp://X@A` are one registration.
    pub fn relay_changed(&mut self, now: Duration, relay: DeckRelay, id: Option<NodeId>) {
        if relay.at() == self.relay.at() && id == self.id {
            self.relay = relay;
            return;
        }
        self.id = id;
        let old = std::mem::replace(&mut self.relay, relay);
        self.from = old.at().filter(|at| self.relay.at() != Some(*at)).cloned();
        self.since = now;
        self.report = HomeReport::Registering;
        self.rtt = None;
        self.acked = None;
    }

    /// A report of the link. `rtt` is its latest relay RTT sample; `acked` says a new
    /// `PONG` or `REG_OK` came since the last report (rule 25, Last keepalive).
    pub fn report(
        &mut self,
        now: Duration,
        report: HomeReport,
        rtt: Option<Duration>,
        acked: bool,
    ) {
        let was = self.report;
        if was == HomeReport::Registered && report != HomeReport::Registered {
            self.since = now;
        }
        if report == HomeReport::Registered {
            self.from = None;
        }
        if acked {
            self.acked = Some(now);
        }
        self.report = report;
        self.rtt = rtt;
    }

    /// Whether the home relay holds a registration.
    pub fn registered(&self) -> bool {
        self.report == HomeReport::Registered
    }

    /// The latest relay RTT sample.
    pub(crate) fn rtt(&self) -> Option<Duration> {
        self.rtt
    }

    /// The age of the last `PONG` or `REG_OK` at `now`.
    pub(crate) fn ack_age(&self, now: Duration) -> Option<Duration> {
        self.acked.map(|at| now.saturating_sub(at))
    }

    /// Whether rule 27's timeout shows at `now`: still registering after
    /// [`REGISTER_TIMEOUT`].
    fn timed_out(&self, now: Duration) -> bool {
        self.report == HomeReport::Registering && now.saturating_sub(self.since) >= REGISTER_TIMEOUT
    }

    /// The Registration row (rules 25 and 27).
    pub(super) fn registration_row(&self, now: Duration) -> StatusRow {
        let (status, text) = match self.report {
            HomeReport::Registered => (Status::Online, "registered".to_owned()),
            HomeReport::Failed(code) => (Status::Error, format!("failed · {code}")),
            // Rule 25b: the row says the link retries; no notice (owner: the spec wins).
            HomeReport::Registering if self.timed_out(now) => (
                Status::Error,
                format!("failed · {TIMEOUT_CODE} · retrying every {RETRY_TEXT}"),
            ),
            HomeReport::Registering => match &self.from {
                Some(from) => (Status::Idle, format!("registering · from {from}")),
                None => (Status::Idle, "registering".to_owned()),
            },
        };
        StatusRow::new(
            "Registration",
            Some(Mark::State(status)),
            text,
            Tone::Normal,
        )
    }

    /// The notice a relay state needs (rule 25b), if any.
    pub(super) fn notice(&self, now: Duration) -> Option<StatusNotice> {
        if self.report == HomeReport::Failed("relay.id_changed") {
            return Some(StatusNotice {
                status: Status::Error,
                lead: None,
                text: "The relay sent another id 3 times. Registering stopped. If the relay \
                       was re-keyed, Re-pin under Relay id; the next contact pins again."
                    .to_owned(),
            });
        }
        let from = self.from.as_ref().filter(|_| !self.timed_out(now))?;
        Some(StatusNotice {
            status: Status::Waiting,
            lead: None,
            text: format!(
                "Relay changed, applied live. Links through {from} stall briefly, then redial."
            ),
        })
    }
}
