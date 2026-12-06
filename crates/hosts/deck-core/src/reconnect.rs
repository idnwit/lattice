//! When to dial a lost worker again (specs/core/01-connectivity.md, Reconnect rules 8–10a), and the
//! deck `Link` FSM that decides it (10-netcore.md › Link). Sans-IO: the caller dials, polls
//! `Conn::status_changed` and sleeps for the delay it gets.

use std::time::Duration;

use lattice_transport::{LinkStatus, PathInfo};

/// First wait after a link ends (rule 8, proposed).
pub const RECONNECT_FIRST: Duration = Duration::from_millis(500);
/// Longest wait between dials (rule 8, proposed).
pub const RECONNECT_MAX: Duration = Duration::from_secs(8);
/// A dial that opens nothing in this time failed (rule 9, proposed).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// The wait before each dial: [`RECONNECT_FIRST`], doubled per failed dial, capped at
/// [`RECONNECT_MAX`]; [`Backoff::reset`] once a link opens (rule 10).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Backoff {
    failed: u32,
}

impl Backoff {
    /// The wait before the next dial; counts that dial as failed until [`Backoff::reset`].
    pub fn next_delay(&mut self) -> Duration {
        // 2^failed times the first wait; past the cap the shift saturates there anyway.
        let factor = 1u32.checked_shl(self.failed).unwrap_or(u32::MAX);
        self.failed = self.failed.saturating_add(1);
        RECONNECT_FIRST
            .checked_mul(factor)
            .map_or(RECONNECT_MAX, |d| d.min(RECONNECT_MAX))
    }

    /// A link opened: the next loss waits [`RECONNECT_FIRST`] again.
    pub fn reset(&mut self) {
        self.failed = 0;
    }
}

/// Where the link to a worker stands (specs/core/01-connectivity.md › Link states).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPhase {
    /// A dial is running.
    Connecting,
    /// Linked and healthy, on this path.
    Up(PathInfo),
    /// Linked, but the peer missed its pings; the connection lives (FR7). Not down.
    Stalled(PathInfo),
    /// The link ended or a dial failed; the next dial waits.
    Lost,
}

/// An input to [`Link::on`] (10-netcore.md › Link, Input column).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEvent {
    /// The dial opened a link on this path, and the deck resubscribed (rule 11).
    Opened(PathInfo),
    /// The dial failed or ran past [`CONNECT_TIMEOUT`].
    DialFailed,
    /// A new `Conn::status_changed` value.
    Status(LinkStatus),
    /// The connection ended: `status_changed` gave `Err`, or a stream failed.
    Ended,
    /// The wait of [`LinkAction::Wait`] is over.
    WaitOver,
    /// The OS saw a network change or a wake (rule 10a).
    NetworkChanged,
}

/// What the owner does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    /// Drop any dial in progress and dial now.
    Dial,
    /// Wait this long, then feed [`LinkEvent::WaitOver`].
    Wait(Duration),
}

/// What input does in the current phase (rule 12, FR8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFate {
    /// It goes on the connection: up, or stalled.
    Send,
    /// It fails with `deck.offline`: connecting or lost. Never queued.
    Offline,
}

/// The deck's one reconnect supervisor for one worker (D55). It extends [`Backoff`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    phase: LinkPhase,
    backoff: Backoff,
}

impl Link {
    /// A link that starts dialing.
    pub fn start() -> (Self, LinkAction) {
        let link = Self {
            phase: LinkPhase::Connecting,
            backoff: Backoff::default(),
        };
        (link, LinkAction::Dial)
    }

    /// The current phase.
    pub fn phase(&self) -> LinkPhase {
        self.phase
    }

    /// True while the owner polls `Conn::status_changed`: up and stalled.
    ///
    /// The owner polls inline, on the connection of the current link only, so a value can
    /// never come from an older connection. A poller spawned apart from the owner would need
    /// an epoch guard: each value tagged with its link's epoch, a stale epoch dropped.
    pub fn polls_status(&self) -> bool {
        matches!(self.phase, LinkPhase::Up(_) | LinkPhase::Stalled(_))
    }

    /// What input does now.
    pub fn input(&self) -> InputFate {
        if self.polls_status() {
            InputFate::Send
        } else {
            InputFate::Offline
        }
    }

    /// Feeds one event; the action to take, if any. An event that does not fit the phase
    /// changes nothing (10-netcore.md › Link, rule 4).
    pub fn on(&mut self, event: LinkEvent) -> Option<LinkAction> {
        use LinkPhase::{Connecting, Lost, Stalled, Up};
        match (self.phase, event) {
            (Connecting, LinkEvent::Opened(path)) => {
                self.backoff.reset();
                self.phase = Up(path);
                None
            }
            (Up(_) | Stalled(_), LinkEvent::Status(status)) => {
                // Only the transport's health moves up ↔ stalled; never a redial (rule 1).
                let path = status.path();
                self.phase = if status.healthy() {
                    Up(path)
                } else {
                    Stalled(path)
                };
                None
            }
            (Connecting, LinkEvent::DialFailed) | (Up(_) | Stalled(_), LinkEvent::Ended) => {
                self.phase = Lost;
                Some(LinkAction::Wait(self.backoff.next_delay()))
            }
            (Lost, LinkEvent::WaitOver) => {
                self.phase = Connecting;
                Some(LinkAction::Dial)
            }
            (_, LinkEvent::NetworkChanged) => self.network_changed(),
            _ => None,
        }
    }

    /// Rule 10a: reset the wait; dial at once unless linked.
    fn network_changed(&mut self) -> Option<LinkAction> {
        self.backoff.reset();
        match self.phase {
            LinkPhase::Connecting | LinkPhase::Lost => {
                self.phase = LinkPhase::Connecting;
                Some(LinkAction::Dial)
            }
            LinkPhase::Up(_) | LinkPhase::Stalled(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
