//! The Status block of Settings › Connectivity, sans-IO (specs/02-connectivity.md, rules
//! 25–28; specs/10-settings.md, rules 30–30a).
//!
//! [`HomeTracker`] follows the home registration across start, live relay changes (rule
//! 20a) and the 15 s failure of rule 27. [`RelayTest`] is the `Test relay` state (rule 28).
//! [`status_block`] turns both, with the deck's settings, into the rows and the notice the
//! view draws. Times are the caller's monotonic clock; the view never reads one.

use std::net::SocketAddr;
use std::time::Duration;

use lattice_key::NodeId;
use lattice_sync_proto::HostPort;

use crate::settings::DeckRelay;
use crate::status::Status;

/// No `REG_OK` within this long shows `failed · relay.timeout` (02-connectivity.md, rule
/// 27; proposed). The link keeps retrying.
pub const REGISTER_TIMEOUT: Duration = Duration::from_secs(15);
/// Below this the relay RTT level is good (02-connectivity.md › Relay RTT; proposed).
pub(crate) const RTT_FAIR: Duration = Duration::from_millis(50);
/// Above this the relay RTT level is poor (02-connectivity.md › Relay RTT; proposed).
pub(crate) const RTT_POOR: Duration = Duration::from_millis(150);
/// The code rule 27 shows when no `REG_OK` came within [`REGISTER_TIMEOUT`].
const TIMEOUT_CODE: &str = "relay.timeout";
/// What a failed bind needs (rule 25; proposed): the settings apply on the next start.
const RESTART_TEXT: &str = "restart needed";

/// The relay RTT level glyph: filled bars and hue (02-connectivity.md › Relay RTT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RttLevel {
    /// Under 50 ms: 3 of 3 bars.
    Good,
    /// 50–150 ms: 2 of 3 bars.
    Fair,
    /// Over 150 ms: 1 of 3 bars.
    Poor,
    /// Down or unregistered: empty bars with a cross.
    Down,
}

impl RttLevel {
    /// The level of one RTT sample.
    pub fn of(rtt: Duration) -> Self {
        if rtt < RTT_FAIR {
            Self::Good
        } else if rtt <= RTT_POOR {
            Self::Fair
        } else {
            Self::Poor
        }
    }
}

/// The glyph before a row's text: a state glyph or the relay RTT level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// A state glyph (tokens.md, State).
    State(Status),
    /// A relay RTT level glyph.
    Rtt(RttLevel),
}

/// The hue of a row's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// `fg`.
    Normal,
    /// `fg/dim`: absent values (`—`) and the direct-only line.
    Dim,
    /// `error`: no path at all (10-settings.md, rule 30a). Always with the error square.
    Error,
}

/// One row of the Status block: label, glyph, text, and a dim suffix (`at 10:14:02`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    label: &'static str,
    mark: Option<Mark>,
    text: String,
    tone: Tone,
    meta: Option<String>,
}

impl StatusRow {
    fn new(label: &'static str, mark: Option<Mark>, text: impl Into<String>, tone: Tone) -> Self {
        Self {
            label,
            mark,
            text: text.into(),
            tone,
            meta: None,
        }
    }

    fn meta(mut self, meta: impl Into<String>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    /// The row label (`Registration`).
    pub fn label(&self) -> &'static str {
        self.label
    }

    /// The glyph before the text, if any.
    pub fn mark(&self) -> Option<Mark> {
        self.mark
    }

    /// The value text (`registered`).
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text's hue.
    pub fn tone(&self) -> Tone {
        self.tone
    }

    /// The dim suffix after the text (`at 10:14:02`, `direct`).
    pub fn suffix(&self) -> Option<&str> {
        self.meta.as_deref()
    }
}

/// The notice line under the peers (02-connectivity.md, rule 25b): a glyph and a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusNotice {
    status: Status,
    lead: Option<&'static str>,
    text: String,
}

impl StatusNotice {
    /// `Waiting` for a warning, `Error` for a stop (components.md › Status notice).
    pub fn status(&self) -> Status {
        self.status
    }

    /// A bold lead before the text (`No path to this deck.`), if any.
    pub fn lead(&self) -> Option<&'static str> {
        self.lead
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// The `Test relay` button (02-connectivity.md, rule 28).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestButton {
    /// Enabled.
    Ready,
    /// A test runs: disabled, spinner and `Testing…`.
    Running,
    /// Relay `none`: disabled, `No home relay: nothing to test`.
    NoRelay,
    /// The deck transport is not bound (yet, or it failed): disabled.
    NoNet,
}

/// The deck transport, as the Status block shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bind<'a> {
    /// Binding at start.
    Binding,
    /// Bound: settings apply live.
    Bound,
    /// The bind failed with this code: nothing applies until a restart.
    Failed(&'a str),
}

/// What the Status block shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusBlock {
    rows: Vec<StatusRow>,
    notice: Option<StatusNotice>,
    test: TestButton,
}

impl StatusBlock {
    /// The rows, top to bottom. The peers follow them; the deck adds those.
    pub fn rows(&self) -> &[StatusRow] {
        &self.rows
    }

    /// The notice under the peers, if a state needs one.
    pub fn notice(&self) -> Option<&StatusNotice> {
        self.notice.as_ref()
    }

    /// The `Test relay` button.
    pub fn test(&self) -> TestButton {
        self.test
    }
}

mod home;
mod relay_test;

pub use home::{HomeReport, HomeTracker};
pub use relay_test::RelayTest;

/// What the deck knows when it draws the Status block.
#[derive(Debug, Clone, Copy)]
pub struct StatusInput<'a> {
    /// The home registration.
    pub home: &'a HomeTracker,
    /// The resolved `lattice.connectivity.direct`.
    pub direct: bool,
    /// This deck's NodeId.
    pub node: NodeId,
    /// `<advertised ip>:<port>` with relay `none`; `None` when unknown.
    pub contact: Option<SocketAddr>,
    /// The `Test relay` state.
    pub test: &'a RelayTest,
    /// Now, on the clock the tracker was fed.
    pub now: Duration,
    /// The deck transport.
    pub bind: Bind<'a>,
}

/// The Status block for `input` (02-connectivity.md, rules 25–28).
pub fn status_block(input: &StatusInput<'_>) -> StatusBlock {
    let home = input.home;
    let mut rows = vec![StatusRow::new(
        "Home relay",
        None,
        home.relay().to_string(),
        Tone::Normal,
    )];
    let (notice, test) = match home.relay() {
        DeckRelay::None => {
            rows.extend(no_relay_rows(input));
            let notice = (!input.direct).then(no_path_notice);
            (notice, TestButton::NoRelay)
        }
        DeckRelay::Relay { at, .. } => {
            rows.extend(relay_rows(input, at));
            // Rule 28 table: the result row shows only with a home relay.
            rows.extend(input.test.row());
            let test = if input.test.running() {
                TestButton::Running
            } else {
                TestButton::Ready
            };
            (home.notice(input.now), test)
        }
    };
    let mut block = StatusBlock { rows, notice, test };
    match input.bind {
        Bind::Bound => {}
        Bind::Binding => block.test = TestButton::NoNet,
        Bind::Failed(code) => unbound(&mut block, code),
    }
    block
}

/// No deck transport: the bind error replaces the registration, which never started, and
/// its notice; nothing can be tested.
fn unbound(block: &mut StatusBlock, code: &str) {
    let failed = StatusRow::new(
        "Registration",
        Some(Mark::State(Status::Error)),
        format!("failed · {code} · {RESTART_TEXT}"),
        Tone::Error,
    );
    if let Some(row) = block.rows.iter_mut().find(|r| r.label == "Registration") {
        *row = failed;
    }
    // A relay's notice speaks of a registration that never started; relay `none` keeps its
    // no-path notice.
    if block.test != TestButton::NoRelay {
        block.notice = None;
    }
    block.test = TestButton::NoNet;
}

/// Rule 25a: relay `none`, direct on or off.
fn no_relay_rows(input: &StatusInput<'_>) -> Vec<StatusRow> {
    let (registration, contact) = if input.direct {
        let registration = StatusRow::new(
            "Registration",
            Some(Mark::State(Status::Offline)),
            "relay none · direct only",
            Tone::Dim,
        );
        let contact = match input.contact {
            Some(addr) => StatusRow::new("Contact", None, at_id(addr, input.node), Tone::Normal)
                .meta("direct"),
            None => StatusRow::new("Contact", None, "—", Tone::Dim),
        };
        (registration, contact)
    } else {
        let registration = StatusRow::new(
            "Registration",
            Some(Mark::State(Status::Error)),
            "no connection",
            Tone::Error,
        );
        (
            registration,
            StatusRow::new("Contact", None, "— none", Tone::Dim),
        )
    };
    vec![
        registration,
        contact,
        StatusRow::new("Relay RTT", None, "—", Tone::Dim),
        StatusRow::new("Last keepalive", None, "—", Tone::Dim),
    ]
}

/// Rule 25: a home relay.
fn relay_rows(input: &StatusInput<'_>, at: &HostPort) -> Vec<StatusRow> {
    let home = input.home;
    let registered = home.registered();
    let address = if registered {
        StatusRow::new("Public address", None, at_id(at, input.node), Tone::Normal)
    } else {
        StatusRow::new("Public address", None, "— (not registered)", Tone::Dim)
    };
    let rtt = match (registered, home.rtt()) {
        (true, Some(rtt)) => StatusRow::new(
            "Relay RTT",
            Some(Mark::Rtt(RttLevel::of(rtt))),
            format!("relay rtt · {}ms", rtt.as_millis()),
            Tone::Normal,
        ),
        // TBD: what does Relay RTT show while registered with no sample yet (rule 26)?
        (true, None) => StatusRow::new("Relay RTT", None, "—", Tone::Dim),
        (false, _) => StatusRow::new(
            "Relay RTT",
            Some(Mark::Rtt(RttLevel::Down)),
            "relay · down",
            Tone::Normal,
        ),
    };
    let keepalive = match home.ack_age(input.now).filter(|_| registered) {
        Some(age) => StatusRow::new("Last keepalive", None, ago(age), Tone::Normal),
        None => StatusRow::new("Last keepalive", None, "—", Tone::Dim),
    };
    vec![home.registration_row(input.now), address, rtt, keepalive]
}

/// The notice of relay `none` with `direct` off (10-settings.md, rule 30a; 02, rule 25b).
fn no_path_notice() -> StatusNotice {
    StatusNotice {
        status: Status::Error,
        lead: Some("No path to this deck."),
        text: "Relay none and direct off: workers cannot reach it, and links to workers \
               without a relay fail. Set a home relay, or turn Upgrade to direct path on."
            .to_owned(),
    }
}

/// `host:port · 7f3a…c91e`: an address and the first and last 4 hex digits of `node`.
fn at_id(at: impl std::fmt::Display, node: NodeId) -> String {
    format!("{at} · {}", short_id(node))
}

/// The first and last 4 hex digits of `node` (`7f3a…c91e`, rule 25).
pub fn short_id(node: NodeId) -> String {
    let hex = node.to_string();
    let head = hex.get(..4).unwrap_or_default();
    let tail = hex.get(hex.len().saturating_sub(4)..).unwrap_or_default();
    format!("{head}…{tail}")
}

/// `4s ago`, in whole seconds.
fn ago(age: Duration) -> String {
    format!("{}s ago", age.as_secs())
}

#[cfg(test)]
mod tests;
