//! What Settings › Connectivity shows, as data (specs/features/settings.md, rules 21, 24–25). No
//! NSH, no I/O.
//!
//! [`rows_of`] gives the Path row of a scope. The deck has no relay setting and no relay
//! Status block (D66).

use lattice_deck_core::{DeckSettings, Scope, Setting};
use lattice_deck_ui::settings::{ConnectivityRows, EditScope};

use super::text;

/// A key the editor writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// `lattice.connectivity.direct`.
    Direct,
}

/// Why an input or a write was not stored (rule 25): a code and its message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldError {
    /// The file holds the key in another form.
    Invalid,
    /// The file is not TOML.
    Parse,
    /// The disk refused the write.
    Write,
}

impl FieldError {
    /// The code and message under the control.
    pub(crate) fn shown(self) -> (String, String) {
        let (code, message) = match self {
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

/// The value `↺` writes to `scope`: the next scope down, so the write removes the key
/// (rules 6 and 24).
pub(crate) fn reset(settings: &DeckSettings, scope: Scope, key: Key) -> Setting {
    let user = settings.stored(Scope::User);
    let below_device = scope == Scope::Device;
    match key {
        Key::Direct => Setting::Direct(user.direct().filter(|_| below_device).unwrap_or(true)),
    }
}

/// The Path row of `scope` with its error (rules 21, 24 and 25): `User` shows the user
/// value, `This deck` the device value over it.
pub(crate) fn rows_of(
    settings: &DeckSettings,
    scope: EditScope,
    errors: RowErrors,
) -> ConnectivityRows {
    let held = settings.stored(scope_of(scope));
    let direct = match scope {
        EditScope::User => settings.stored(Scope::User).direct().unwrap_or(true),
        EditScope::Device => settings.direct(),
    };
    ConnectivityRows {
        scope: scope.name().to_owned(),
        direct,
        direct_modified: held.direct().map(|_| text::DIRECT_DEFAULT.to_owned()),
        direct_error: errors.direct.map(FieldError::shown),
    }
}

#[cfg(test)]
mod tests;
