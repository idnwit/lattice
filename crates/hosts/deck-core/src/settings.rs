//! The deck's Connectivity settings in `deck/settings.toml` until the settings registry
//! exists (specs/10-settings.md, rules 11, 29–31, 29a–29c; D54). Sans-IO.
//!
//! Read: `lattice.connectivity.relay` and `lattice.connectivity.direct`, `[device]` over
//! `[user]` over the default, and the map `lattice.connectivity.relay_id` (device scope).
//! Write: one pin, added as a line under `[device.lattice.connectivity.relay_id]`, so every
//! other line and comment stays; and an editor write of `relay` or `direct`
//! ([`write_setting`], rule 29c).

use std::collections::BTreeMap;
use std::fmt;

use lattice_key::NodeId;
use lattice_sync_proto::{HostError, HostPort};

mod write;

pub use write::{Setting, write_setting};

/// Key path of the home relay under a scope table.
const RELAY: [&str; 3] = ["lattice", "connectivity", "relay"];
/// Key path of the direct path switch under a scope table.
const DIRECT: [&str; 3] = ["lattice", "connectivity", "direct"];
/// Key path of the pin map under `[device]`.
const RELAY_ID: [&str; 3] = ["lattice", "connectivity", "relay_id"];
/// The table header pins are written under.
const PIN_HEADER: &str = "[device.lattice.connectivity.relay_id]";
/// Text prefix of a relay URL.
const UDP_PREFIX: &str = "udp://";

/// The value of `lattice.connectivity.relay`: `none` or `udp://[<relay id>@]<host>:<port>`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeckRelay {
    /// No home relay: peers reach the deck directly (the default).
    #[default]
    None,
    /// A home relay at `at`.
    Relay {
        /// Where the relay listens.
        at: HostPort,
        /// An id inside the URL: an explicit pin that always wins (rule 29).
        id: Option<NodeId>,
    },
}

impl DeckRelay {
    /// The relay's `host:port`; `None` for `none`.
    pub(crate) fn at(&self) -> Option<&HostPort> {
        match self {
            Self::None => None,
            Self::Relay { at, .. } => Some(at),
        }
    }
}

impl std::str::FromStr for DeckRelay {
    type Err = HostError;

    /// Canonical forms only; an id prints in lower case.
    fn from_str(s: &str) -> Result<Self, HostError> {
        if s == "none" {
            return Ok(Self::None);
        }
        let rest = s.strip_prefix(UDP_PREFIX).ok_or(HostError)?;
        let (id, at) = match rest.split_once('@') {
            Some((id, at)) => (Some(id.parse::<NodeId>().map_err(|_| HostError)?), at),
            None => (None, rest),
        };
        Ok(Self::Relay {
            at: at.parse()?,
            id,
        })
    }
}

impl fmt::Display for DeckRelay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("none"),
            Self::Relay { at, id: Some(id) } => write!(f, "{UDP_PREFIX}{id}@{at}"),
            Self::Relay { at, id: None } => write!(f, "{UDP_PREFIX}{at}"),
        }
    }
}

/// A scope the editor writes to (specs/10-settings.md, rules 10, 11 and 21).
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
    relay: Option<DeckRelay>,
    direct: Option<bool>,
}

impl Stored {
    /// `lattice.connectivity.relay`, when the scope holds a valid value.
    pub fn relay(&self) -> Option<&DeckRelay> {
        self.relay.as_ref()
    }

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

/// The Connectivity settings the deck uses: what each scope holds, and the pins.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DeckSettings {
    user: Stored,
    device: Stored,
    pins: BTreeMap<HostPort, NodeId>,
}

impl DeckSettings {
    /// Resolves the file text. An invalid value is logged and skipped: the next scope down
    /// applies (rules 7 and 29b).
    ///
    /// # Errors
    ///
    /// [`SettingsError::Parse`] when the text is not TOML; the caller then uses defaults.
    pub fn parse(text: &str) -> Result<Self, SettingsError> {
        let table: toml::Table = toml::from_str(text).map_err(|_| SettingsError::Parse)?;
        Ok(Self {
            user: read_scope(&table, Scope::User),
            device: read_scope(&table, Scope::Device),
            pins: read_pins(&table),
        })
    }

    /// The home relay: `[device]` over `[user]` over `none` (rules 12 and 29a).
    pub fn relay(&self) -> &DeckRelay {
        const NONE: &DeckRelay = &DeckRelay::None;
        self.device.relay().or(self.user.relay()).unwrap_or(NONE)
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

    /// The pin for the relay at `at`, home or a worker's (rule 29).
    pub fn pin(&self, at: &HostPort) -> Option<NodeId> {
        self.pins.get(at).copied()
    }

    /// The id the home relay registers with: the URL id, else its pin (rule 29).
    pub fn home_id(&self) -> Option<NodeId> {
        match self.relay() {
            DeckRelay::None => None,
            DeckRelay::Relay { id: Some(id), .. } => Some(*id),
            DeckRelay::Relay { at, id: None } => self.pin(at),
        }
    }

    /// Both scopes: what a pin write keeps unchanged.
    fn scopes(&self) -> (&Stored, &Stored) {
        (&self.user, &self.device)
    }
}

/// The valid values of `scope`; an invalid one is logged and skipped (rules 7 and 29b).
fn read_scope(table: &toml::Table, scope: Scope) -> Stored {
    let name = scope.table();
    let relay = lookup(table, name, &RELAY).and_then(|value| {
        let relay = value.as_str().map(str::parse::<DeckRelay>);
        let code = match relay {
            Some(Ok(relay)) => return Some(relay),
            Some(Err(_)) => "settings.pattern_mismatch",
            None => "settings.invalid",
        };
        tracing::warn!(scope = name, code, "relay setting skipped");
        None
    });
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
    Stored { relay, direct }
}

/// Every valid entry of the device pin map; others are logged and skipped.
fn read_pins(table: &toml::Table) -> BTreeMap<HostPort, NodeId> {
    let mut pins = BTreeMap::new();
    let Some(map) = lookup(table, "device", &RELAY_ID).and_then(toml::Value::as_table) else {
        return pins;
    };
    for (at, id) in map {
        let at = at.parse::<HostPort>().ok();
        let id = id.as_str().and_then(|s| s.parse::<NodeId>().ok());
        match (at, id) {
            (Some(at), Some(id)) => {
                pins.insert(at, id);
            }
            _ => tracing::warn!(code = "settings.invalid", "relay id pin skipped"),
        }
    }
    pins
}

/// `table[scope][path..]`.
fn lookup<'a>(table: &'a toml::Table, scope: &str, path: &[&str]) -> Option<&'a toml::Value> {
    let mut value = table.get(scope)?;
    for key in path {
        value = value.as_table()?.get(*key)?;
    }
    Some(value)
}

/// `text` with the pin `at` → `id` added (rule 31). An entry for `at` stays as it is: a
/// first contact never replaces a pin. The result must parse and read the pin back.
///
/// # Errors
///
/// [`SettingsError::Parse`] when `text` is not TOML (it is never written, rule 29b);
/// [`SettingsError::Invalid`] when the pin table is defined in a form this edit cannot
/// extend.
pub fn add_pin(text: &str, at: &HostPort, id: NodeId) -> Result<String, SettingsError> {
    let current = DeckSettings::parse(text)?;
    if current.pin(at).is_some() {
        return Ok(text.to_owned());
    }
    let entry = format!("\"{at}\" = \"{id}\"");
    let mut lines: Vec<&str> = text.lines().collect();
    match lines.iter().position(|l| l.trim() == PIN_HEADER) {
        Some(header) => lines.insert(header.saturating_add(1), &entry),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push("");
            }
            lines.push(PIN_HEADER);
            lines.push(&entry);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let written = DeckSettings::parse(&out).map_err(|_| SettingsError::Invalid)?;
    let others = current.pins.iter().all(|(k, v)| written.pin(k) == Some(*v));
    let kept = others && written.scopes() == current.scopes() && written.pin(at) == Some(id);
    kept.then_some(out).ok_or(SettingsError::Invalid)
}

/// `text` without the pin of `at` (specs/10-settings.md, rule 31a). Text without that pin
/// stays as it is. The result must parse, lack the pin, and keep every other value.
///
/// # Errors
///
/// [`SettingsError::Parse`] when `text` is not TOML (it is never written, rule 29b);
/// [`SettingsError::Invalid`] when the pin is not a line under the table the deck writes.
pub fn remove_pin(text: &str, at: &HostPort) -> Result<String, SettingsError> {
    let current = DeckSettings::parse(text)?;
    if current.pin(at).is_none() {
        return Ok(text.to_owned());
    }
    let mut in_pins = false;
    let lines = text.lines().filter(|line| {
        let l = line.trim();
        if l.starts_with('[') {
            in_pins = l == PIN_HEADER;
            return true;
        }
        !(in_pins && pin_key(l).is_some_and(|k| &k == at))
    });
    let mut out = lines.collect::<Vec<_>>().join("\n");
    out.push('\n');
    let written = DeckSettings::parse(&out).map_err(|_| SettingsError::Invalid)?;
    let mut want = current.pins.clone();
    want.remove(at);
    let kept = written.pins == want && written.scopes() == current.scopes();
    kept.then_some(out).ok_or(SettingsError::Invalid)
}

/// The `host:port` key of a pin line `"host:port" = "<id>"`.
fn pin_key(line: &str) -> Option<HostPort> {
    let (key, _) = line.split_once('=')?;
    let key = key.trim();
    let key = key
        .strip_prefix('"')
        .and_then(|k| k.strip_suffix('"'))
        .unwrap_or(key);
    key.parse().ok()
}

#[cfg(test)]
mod tests;
