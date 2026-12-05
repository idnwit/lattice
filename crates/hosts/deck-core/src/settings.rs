//! The deck's Connectivity settings in `deck/settings.toml` until the settings registry
//! exists (specs/features/settings.md, rules 11 and 12; D66). Sans-IO.
//!
//! Read: `lattice.connectivity.direct`, `[device]` over `[user]` over the default. The deck
//! has no relay setting (D66): an old `lattice.connectivity.relay` or `relay_id` key is
//! ignored. Write: an editor write of `direct` ([`write_setting`]).

mod write;

pub use write::{Setting, write_setting};

/// Key path of the direct path switch under a scope table.
const DIRECT: [&str; 3] = ["lattice", "connectivity", "direct"];

/// A scope the editor writes to (specs/features/settings.md, rules 10, 11 and 21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// `User`: the `[user]` table. On the deck until the `user/meta` Doc exists (rule 11).
    User,
    /// `This deck`: the `[device]` table, never synced. It overrides `User`.
    Device,
}

impl Scope {
    /// The table of `deck/settings.toml` that holds the scope (rule 11).
    fn table(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Device => "device",
        }
    }
}

/// The valid Connectivity values one scope holds; `None` where it holds none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stored {
    direct: Option<bool>,
}

impl Stored {
    /// `lattice.connectivity.direct`, when the scope holds a valid value.
    pub fn direct(&self) -> Option<bool> {
        self.direct
    }
}

/// `deck/settings.toml` does not parse, or a write cannot be made to it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    /// The file is not TOML (`settings.parse`, rule 29b).
    #[error("not TOML")]
    Parse,
    /// The key is not in the form the deck writes, or the write did not read back.
    #[error("not written")]
    Invalid,
}

impl SettingsError {
    /// Stable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Parse => "settings.parse",
            Self::Invalid => "settings.invalid",
        }
    }
}

/// The Connectivity settings the deck uses: what each scope holds.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeckSettings {
    user: Stored,
    device: Stored,
}

impl DeckSettings {
    /// Resolves the file text. An invalid value is logged and skipped: the next scope down
    /// applies (rule 7).
    ///
    /// # Errors
    ///
    /// [`SettingsError::Parse`] when the text is not TOML; the caller then uses defaults.
    pub fn parse(text: &str) -> Result<Self, SettingsError> {
        let table: toml::Table = toml::from_str(text).map_err(|_| SettingsError::Parse)?;
        Ok(Self {
            user: read_scope(&table, Scope::User),
            device: read_scope(&table, Scope::Device),
        })
    }

    /// Whether links may take a direct path: `[device]` over `[user]` over `true`
    /// (10-settings.md › Connectivity (deck); 02-connectivity.md, rule 2).
    pub fn direct(&self) -> bool {
        self.device.direct().or(self.user.direct()).unwrap_or(true)
    }

    /// The valid values `scope` holds: the rows the editor marks modified (rule 24).
    pub fn stored(&self, scope: Scope) -> &Stored {
        match scope {
            Scope::User => &self.user,
            Scope::Device => &self.device,
        }
    }
}

/// The valid values of `scope`; an invalid one is logged and skipped (rule 7).
fn read_scope(table: &toml::Table, scope: Scope) -> Stored {
    let name = scope.table();
    let direct = lookup(table, name, &DIRECT).and_then(|value| {
        let direct = value.as_bool();
        if direct.is_none() {
            tracing::warn!(
                scope = name,
                code = "settings.invalid",
                "direct setting skipped"
            );
        }
        direct
    });
    Stored { direct }
}

/// `table[scope][path..]`.
fn lookup<'a>(table: &'a toml::Table, scope: &str, path: &[&str]) -> Option<&'a toml::Value> {
    let mut value = table.get(scope)?;
    for key in path {
        value = value.as_table()?.get(*key)?;
    }
    Some(value)
}

#[cfg(test)]
mod tests;
