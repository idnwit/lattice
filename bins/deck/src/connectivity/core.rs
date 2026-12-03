//! The connectivity owner's state, sans-IO (specs/10-settings.md, rules 25, 29–31;
//! specs/02-connectivity.md, rules 20a, 25–28; verification.md › Sans-IO cores).
//!
//! [`ConnCore`] takes the user's commands, the file and link results, and the clock, and
//! answers with [`Effect`]s: the shell ([`super`]) writes the file off the engine thread,
//! calls the deck transport, and feeds each result back. It holds the settings as applied,
//! the home registration ([`HomeTracker`]), `Test relay` ([`RelayTest`]) and each row's
//! error.

use std::net::SocketAddr;
use std::time::Duration;

use lattice_deck_core::{
    Bind, DeckRelay, DeckSettings, HomeReport, HomeTracker, RelayTest, Scope, Setting, StatusBlock,
    StatusInput, status_block,
};
use lattice_key::NodeId;
use lattice_link::{Registration, RelayStatus};
use lattice_sync_proto::HostPort;

pub(crate) use super::report::{clock, home_report};
pub(crate) use crate::net::RELAY_UNRESOLVED;
use crate::settings::model::{FieldError, Key, RowErrors, relay_input, reset};

/// A home relay whose name did not resolve is tried again this often (02-connectivity.md,
/// rule 25b; proposed): fixing DNS or the network needs no restart.
pub(crate) const RESOLVE_RETRY: Duration = Duration::from_secs(5);

/// A user action on the Connectivity page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConnCmd {
    /// Enter in the Home relay field of `scope`: the text as typed.
    Relay(Scope, String),
    /// The direct switch of `scope`.
    Direct(Scope, bool),
    /// `↺` on `key` in `scope`.
    Reset(Scope, Key),
    /// `Test relay`.
    Test,
    /// `Re-pin` on the current relay.
    Repin,
    /// The scope switch moved: the errors of the other scope go.
    ClearErrors,
}

/// What the shell does for the core; each answer goes back to the method named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Write `value` to `scope` of `deck/settings.toml`, then reread it:
    /// [`ConnCore::written`].
    Write(Scope, Setting),
    /// Write the pin `at` → `id` on first contact, then reread: [`ConnCore::pinned`].
    AddPin(HostPort, NodeId),
    /// Remove the pin of `at` (`Re-pin`), then reread: [`ConnCore::unpinned`].
    RemovePin(HostPort),
    /// Move the home registration to these settings' relay: [`ConnCore::relay_set`].
    SetRelay(DeckSettings),
    /// Turn direct paths on or off.
    SetDirect(bool),
    /// Run `Test relay`: [`ConnCore::tested`].
    Test,
}

/// What the deck transport was bound with, and what it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bound {
    /// The relay setting it read.
    pub(crate) relay: DeckRelay,
    /// The direct setting it read.
    pub(crate) direct: bool,
    /// The address the link registers the home relay at; `None` with relay `none`, or
    /// when its name did not resolve.
    pub(crate) resolved: Option<SocketAddr>,
    /// `<ip>:<port>` with relay `none`.
    pub(crate) contact: Option<SocketAddr>,
}

/// The deck transport, as the core knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NetState {
    /// Binding at start.
    Binding,
    /// Bound.
    Bound,
    /// The bind failed with this code.
    Failed(String),
}

/// The owner's state. No I/O, no clock of its own.
pub(crate) struct ConnCore {
    /// The settings as last read.
    settings: DeckSettings,
    node: Option<NodeId>,
    net: NetState,
    home: HomeTracker,
    test: RelayTest,
    /// The address the link registers the home relay at.
    resolved: Option<SocketAddr>,
    /// The link's last answer time the tracker saw.
    last_ack: Option<Duration>,
    /// `<ip>:<port>` with relay `none`.
    contact: Option<SocketAddr>,
    /// A pin write for the current relay was asked for: never again on the next `PONG`.
    pin_asked: bool,
    errors: RowErrors,
    /// When to resolve the home relay again, after `relay.unresolved`.
    retry_at: Option<Duration>,
}

impl ConnCore {
    /// The owner at `now`, with `settings` as read at start and the deck's NodeId.
    pub(crate) fn new(settings: DeckSettings, node: Option<NodeId>, now: Duration) -> Self {
        Self {
            home: HomeTracker::new(now, settings.relay().clone(), settings.home_id()),
            settings,
            node,
            net: NetState::Binding,
            test: RelayTest::default(),
            resolved: None,
            last_ack: None,
            contact: None,
            pin_asked: false,
            errors: RowErrors::default(),
            retry_at: None,
        }
    }

    /// The settings as last read.
    pub(crate) fn settings(&self) -> &DeckSettings {
        &self.settings
    }

    /// Each row's last error.
    pub(crate) fn errors(&self) -> RowErrors {
        self.errors
    }

    /// The deck transport's state.
    pub(crate) fn net(&self) -> &NetState {
        &self.net
    }

    /// The transport is bound with `relay` and `direct` as read then: the home address the
    /// link registers at, and the contact. Edits made while it bound apply now; a relay
    /// that did not resolve is tried again.
    pub(crate) fn bound(&mut self, bound: Bound, now: Duration) -> Vec<Effect> {
        self.net = NetState::Bound;
        self.resolved = bound.resolved;
        self.contact = bound.contact;
        let mut effects = Vec::new();
        if bound.relay != *self.settings.relay() {
            effects.extend(self.apply_relay(now));
        } else if bound.relay != DeckRelay::None && bound.resolved.is_none() {
            self.unresolved(RELAY_UNRESOLVED, now);
        }
        if bound.direct != self.settings.direct() {
            effects.push(Effect::SetDirect(self.settings.direct()));
        }
        effects
    }

    /// The bind failed with `code`: nothing applies until a restart.
    pub(crate) fn bind_failed(&mut self, code: String) {
        self.net = NetState::Failed(code);
    }

    /// One user action.
    pub(crate) fn on_cmd(&mut self, cmd: ConnCmd) -> Vec<Effect> {
        match cmd {
            ConnCmd::Relay(scope, text) => match relay_input(&text) {
                Ok(relay) => vec![Effect::Write(scope, Setting::Relay(relay))],
                Err(e) => {
                    self.errors.relay = Some(e);
                    Vec::new()
                }
            },
            ConnCmd::Direct(scope, on) => vec![Effect::Write(scope, Setting::Direct(on))],
            ConnCmd::Reset(scope, key) => {
                vec![Effect::Write(scope, reset(&self.settings, scope, key))]
            }
            ConnCmd::Test => self.start_test(),
            ConnCmd::Repin => self.repin(),
            ConnCmd::ClearErrors => {
                self.errors = RowErrors::default();
                Vec::new()
            }
        }
    }

    /// The write of `key` ended: the file as reread, or why it was not stored (rule 25).
    pub(crate) fn written(
        &mut self,
        key: Key,
        result: Result<DeckSettings, FieldError>,
        now: Duration,
    ) -> Vec<Effect> {
        let slot = match key {
            Key::Relay => &mut self.errors.relay,
            Key::Direct => &mut self.errors.direct,
        };
        match result {
            Ok(settings) => {
                *slot = None;
                self.reload(settings, now)
            }
            Err(e) => {
                *slot = Some(e);
                Vec::new()
            }
        }
    }

    /// The file as reread: applies a changed resolved `relay` or `direct` live (rule 29a).
    /// A pin alone moves no registration: it is written on first contact (rule 31).
    fn reload(&mut self, settings: DeckSettings, now: Duration) -> Vec<Effect> {
        let old = std::mem::replace(&mut self.settings, settings);
        let mut effects = Vec::new();
        if old.relay() != self.settings.relay() {
            effects.extend(self.apply_relay(now));
        }
        if old.direct() != self.settings.direct() && self.net == NetState::Bound {
            effects.push(Effect::SetDirect(self.settings.direct()));
        }
        effects
    }

    /// The home relay changed, or re-pinned: register there at once (rule 20a).
    fn apply_relay(&mut self, now: Duration) -> Vec<Effect> {
        let (relay, id) = (self.settings.relay().clone(), self.settings.home_id());
        self.home.relay_changed(now, relay, id);
        self.last_ack = None;
        self.pin_asked = false;
        self.retry_at = None;
        // The old relay's statuses count for nothing until the link moved.
        self.resolved = None;
        if self.net == NetState::Bound {
            vec![Effect::SetRelay(self.settings.clone())]
        } else {
            Vec::new()
        }
    }

    /// The link moved the home registration: the address it registers at, or why not; and
    /// the contact with relay `none`.
    pub(crate) fn relay_set(
        &mut self,
        result: Result<Option<SocketAddr>, &'static str>,
        contact: Option<SocketAddr>,
        now: Duration,
    ) {
        self.contact = contact;
        match result {
            Ok(addr) => {
                self.resolved = addr;
                self.retry_at = None;
            }
            Err(code) => self.unresolved(code, now),
        }
    }

    /// The home relay did not resolve: it shows failed, and is tried again after
    /// [`RESOLVE_RETRY`].
    fn unresolved(&mut self, code: &'static str, now: Duration) {
        self.resolved = None;
        self.home.report(now, HomeReport::Failed(code), None, false);
        self.retry_at = Some(now + RESOLVE_RETRY);
    }

    /// The clock moved to `now`: a due retry resolves the home relay again.
    pub(crate) fn tick(&mut self, now: Duration) -> Vec<Effect> {
        let due = self.retry_at.is_some_and(|at| at <= now);
        let relay = *self.settings.relay() != DeckRelay::None;
        if due && relay && self.net == NetState::Bound {
            self.retry_at = None;
            vec![Effect::SetRelay(self.settings.clone())]
        } else {
            Vec::new()
        }
    }

    /// A new home status: feed the tracker, and ask for the pin on the first `REG_OK`
    /// (rule 31). A status of another address is the relay left behind: it is dropped.
    pub(crate) fn on_home(&mut self, status: Option<RelayStatus>, now: Duration) -> Vec<Effect> {
        let Some(status) = status.filter(|s| Some(s.relay()) == self.resolved) else {
            return Vec::new();
        };
        let (report, rtt, acked) = home_report(&status, self.last_ack);
        self.last_ack = status.last_ack();
        self.home.report(now, report, rtt, acked);
        self.pin(&status)
    }

    /// The pin of the home relay on its first contact: only for a URL without an id, never
    /// over a pin, and asked once per relay.
    fn pin(&mut self, status: &RelayStatus) -> Vec<Effect> {
        let DeckRelay::Relay { at, id: None } = self.settings.relay() else {
            return Vec::new();
        };
        let registered = matches!(status.registration(), Registration::Registered { .. });
        let unpinned = self.settings.pin(at).is_none() && !self.pin_asked;
        match status.relay_id() {
            Some(id) if registered && unpinned => {
                self.pin_asked = true;
                vec![Effect::AddPin(at.clone(), id)]
            }
            _ => Vec::new(),
        }
    }

    /// The pin write ended: the file as reread. A failed write is not asked again until the
    /// relay changes.
    pub(crate) fn pinned(&mut self, result: Result<DeckSettings, FieldError>) {
        if let Ok(settings) = result {
            self.settings = settings;
        }
    }

    /// `Re-pin` (rule 31): removes the current relay's pin, when it has one.
    fn repin(&mut self) -> Vec<Effect> {
        match self.settings.relay() {
            DeckRelay::Relay { at, .. } if self.settings.pin(at).is_some() => {
                vec![Effect::RemovePin(at.clone())]
            }
            _ => Vec::new(),
        }
    }

    /// The pin removal ended: the home registers again, unpinned, and its next contact pins
    /// again; or the code shows under Relay id.
    pub(crate) fn unpinned(
        &mut self,
        result: Result<DeckSettings, FieldError>,
        now: Duration,
    ) -> Vec<Effect> {
        match result {
            Ok(settings) => {
                self.errors.relay_id = None;
                self.settings = settings;
                self.apply_relay(now)
            }
            Err(e) => {
                self.errors.relay_id = Some(e);
                Vec::new()
            }
        }
    }

    /// `Test relay` (rule 28): one at a time, only with a home relay and a transport.
    fn start_test(&mut self) -> Vec<Effect> {
        let relay = *self.settings.relay() != DeckRelay::None;
        if relay && self.net == NetState::Bound && self.test.start() {
            vec![Effect::Test]
        } else {
            Vec::new()
        }
    }

    /// The test ended at `at` (`HH:MM:SS`): its RTT or failure code.
    pub(crate) fn tested(&mut self, result: Result<Duration, String>, at: String) {
        self.test.finish(result, at);
    }

    /// The contact moved with the network (relay `none` only).
    pub(crate) fn contact_moved(&mut self, contact: Option<SocketAddr>) {
        if *self.settings.relay() == DeckRelay::None {
            self.contact = contact;
        }
    }

    /// The Status block at `now`; `None` without the deck's NodeId.
    pub(crate) fn block(&self, now: Duration) -> Option<StatusBlock> {
        let node = self.node?;
        Some(status_block(&StatusInput {
            home: &self.home,
            direct: self.settings.direct(),
            node,
            contact: self.contact,
            test: &self.test,
            now,
            bind: match &self.net {
                NetState::Binding => Bind::Binding,
                NetState::Bound => Bind::Bound,
                NetState::Failed(code) => Bind::Failed(code),
            },
        }))
    }
}

#[cfg(test)]
mod tests;
