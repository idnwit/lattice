//! What Settings › Connectivity shows, as data (specs/10-settings.md, rules 21, 24–25, 29–31;
//! specs/02-connectivity.md, rules 25–28). No NSH, no I/O.
//!
//! [`rows_of`] gives the Relay and Path rows of a scope; [`status_view`] maps deck-core's
//! Status block onto the view's, with one Link chip for the active worker's link.

use lattice_deck_core::{
    DeckRelay, DeckSettings, Mark, RttLevel, Scope, Setting, Status as CoreStatus, StatusBlock,
    StatusRow, TestButton, Tone, short_id,
};
use lattice_deck_ui::components::Status as UiStatus;
use lattice_deck_ui::settings::{
    ConnectivityRows, EditScope, Mark as UiMark, PeerChip, RttLevel as UiRtt, StatusLine,
    StatusNote, StatusTone, StatusView, TestState,
};

use super::text;
use crate::status::LinkState;

/// A key the editor writes (rule 29c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// `lattice.connectivity.relay`.
    Relay,
    /// `lattice.connectivity.direct`.
    Direct,
}

/// Why an input or a write was not stored (rule 25): a code and its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldError {
    /// Not `none` or a canonical relay URL.
    PatternMismatch,
    /// The file holds the key in another form (rule 29c).
    Invalid,
    /// The file is not TOML (rule 29b).
    Parse,
    /// The disk refused the write.
    Write,
}

impl FieldError {
    /// The code and message under the control.
    pub(crate) fn shown(self) -> (String, String) {
        let (code, message) = match self {
            Self::PatternMismatch => (text::PATTERN_MISMATCH, text::PATTERN_MISMATCH_TEXT),
            Self::Invalid => (text::INVALID, text::INVALID_TEXT),
            Self::Parse => (text::PARSE, text::PARSE_TEXT),
            Self::Write => (text::WRITE, text::WRITE_TEXT),
        };
        (code.to_owned(), message.to_owned())
    }

    /// The error of a failed `DeckFiles::write_setting`: its `SettingsError` code, else a
    /// disk error.
    pub(crate) fn of_write(e: &std::io::Error) -> Self {
        let code = e.get_ref().map(ToString::to_string);
        match code.as_deref() {
            Some(c) if c == text::INVALID => Self::Invalid,
            Some(c) if c == text::PARSE => Self::Parse,
            _ => Self::Write,
        }
    }
}

/// Each row's last error (rule 25): it shows under its own control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RowErrors {
    /// The Home relay input or its write.
    pub(crate) relay: Option<FieldError>,
    /// `Re-pin`.
    pub(crate) relay_id: Option<FieldError>,
    /// The direct switch's write.
    pub(crate) direct: Option<FieldError>,
}

/// The deck-core scope of the scope switch.
pub(crate) fn scope_of(scope: EditScope) -> Scope {
    match scope {
        EditScope::User => Scope::User,
        EditScope::Device => Scope::Device,
    }
}

/// The Home relay input as typed (rule 29): `none` or a canonical relay URL.
pub(crate) fn relay_input(text: &str) -> Result<DeckRelay, FieldError> {
    text.parse().map_err(|_| FieldError::PatternMismatch)
}

/// The value `↺` writes to `scope`: the next scope down, so the write removes the key
/// (rules 6 and 24).
pub(crate) fn reset(settings: &DeckSettings, scope: Scope, key: Key) -> Setting {
    let user = settings.stored(Scope::User);
    let below_device = scope == Scope::Device;
    match key {
        Key::Relay => {
            let user = user.relay().filter(|_| below_device);
            Setting::Relay(user.cloned().unwrap_or_default())
        }
        Key::Direct => Setting::Direct(user.direct().filter(|_| below_device).unwrap_or(true)),
    }
}

/// The Relay and Path rows of `scope`, each with its error (rules 21, 24 and 25): `User` shows the user value, `This
/// deck` the device value over it. The Relay id row shows the pin of the resolved home relay
/// (rule 31).
pub(crate) fn rows_of(
    settings: &DeckSettings,
    scope: EditScope,
    errors: RowErrors,
) -> ConnectivityRows {
    let held = settings.stored(scope_of(scope));
    let (relay, direct) = match scope {
        EditScope::User => {
            let user = settings.stored(Scope::User);
            let relay = user.relay().cloned().unwrap_or_default();
            (relay, user.direct().unwrap_or(true))
        }
        EditScope::Device => (settings.relay().clone(), settings.direct()),
    };
    let relay_id = match settings.relay() {
        DeckRelay::Relay { at, .. } => settings.pin(at).map(short_id),
        DeckRelay::None => None,
    };
    ConnectivityRows {
        scope: scope.name().to_owned(),
        relay: relay.to_string(),
        relay_modified: held.relay().map(|_| text::RELAY_DEFAULT.to_owned()),
        relay_error: errors.relay.map(FieldError::shown),
        relay_id,
        relay_id_error: errors.relay_id.map(FieldError::shown),
        direct,
        direct_modified: held.direct().map(|_| text::DIRECT_DEFAULT.to_owned()),
        direct_error: errors.direct.map(FieldError::shown),
    }
}

/// The view's Status block: deck-core's rows, notice and button, then one Link chip for the
/// active worker's link (02-connectivity.md, rule 25, Per peer).
pub(crate) fn status_view(block: &StatusBlock, link: &LinkState) -> StatusView {
    let rows = block.rows().iter().map(line).collect();
    let notice = block.notice().map(|n| StatusNote {
        status: ui_status(n.status()),
        lead: n.lead().map(str::to_owned),
        text: n.text().to_owned(),
    });
    let peers = match link {
        LinkState::NoWorker => Vec::new(),
        _ => vec![PeerChip {
            status: link.status(),
            text: link.text(),
        }],
    };
    let test = match block.test() {
        TestButton::Ready => TestState::Ready,
        TestButton::Running => TestState::Running,
        TestButton::NoRelay => TestState::NoRelay,
        TestButton::NoNet => TestState::NoNet,
    };
    StatusView {
        rows,
        peers,
        notice,
        test,
    }
}

fn line(row: &StatusRow) -> StatusLine {
    StatusLine {
        label: row.label().to_owned(),
        mark: row.mark().map(|m| match m {
            Mark::State(s) => UiMark::State(ui_status(s)),
            Mark::Rtt(level) => UiMark::Rtt(ui_rtt(level)),
        }),
        text: row.text().to_owned(),
        tone: match row.tone() {
            Tone::Normal => StatusTone::Normal,
            Tone::Dim => StatusTone::Dim,
            Tone::Error => StatusTone::Error,
        },
        suffix: row.suffix().map(str::to_owned),
    }
}

fn ui_rtt(level: RttLevel) -> UiRtt {
    match level {
        RttLevel::Good => UiRtt::Good,
        RttLevel::Fair => UiRtt::Fair,
        RttLevel::Poor => UiRtt::Poor,
        RttLevel::Down => UiRtt::Down,
    }
}

/// deck-core's state onto the glyph's (deck-ui `Status`, TBD there: one crate owns both).
fn ui_status(status: CoreStatus) -> UiStatus {
    match status {
        CoreStatus::Online => UiStatus::Online,
        CoreStatus::Relay => UiStatus::Relay,
        CoreStatus::Agent => UiStatus::Agent,
        CoreStatus::Waiting => UiStatus::Waiting,
        CoreStatus::Error => UiStatus::Error,
        CoreStatus::Offline => UiStatus::Offline,
        CoreStatus::Idle => UiStatus::Idle,
    }
}

#[cfg(test)]
mod tests;
