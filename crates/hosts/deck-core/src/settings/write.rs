//! The editor's write of `relay` and `direct` (specs/10-settings.md, rule 29c). Sans-IO.
//!
//! A write edits one line under the `[user]` or `[device]` header, the dotted key
//! `lattice.connectivity.<key>`, so every other line and comment stays. A value equal to
//! the next scope down removes the line instead (rule 6). The result must parse and equal
//! the old file with only that key changed; otherwise nothing is written.

use super::{DeckRelay, DeckSettings, Scope, SettingsError};

/// The tables above a Connectivity key, under a scope table.
const PATH: [&str; 2] = ["lattice", "connectivity"];

/// One Connectivity value the editor writes (rule 29c). Typed, so an invalid value never
/// reaches the file (rule 5): a relay URL is checked when it parses into [`DeckRelay`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    /// `lattice.connectivity.relay`.
    Relay(DeckRelay),
    /// `lattice.connectivity.direct`.
    Direct(bool),
}

impl Setting {
    /// The key under `lattice.connectivity`.
    fn key(&self) -> &'static str {
        match self {
            Self::Relay(_) => "relay",
            Self::Direct(_) => "direct",
        }
    }

    /// The TOML value.
    fn value(&self) -> toml::Value {
        match self {
            Self::Relay(relay) => toml::Value::String(relay.to_string()),
            Self::Direct(on) => toml::Value::Boolean(*on),
        }
    }

    /// The value as TOML text. A canonical relay URL holds no quote or backslash (rule 29),
    /// and the read-back check refuses any text that parses to another value.
    fn text(&self) -> String {
        match self {
            Self::Relay(relay) => format!("\"{relay}\""),
            Self::Direct(on) => on.to_string(),
        }
    }

    /// Whether the scope below `scope` resolves to this value (rule 6): the user value or
    /// the default below `This deck`, the default below `User`.
    fn is_below(&self, current: &DeckSettings, scope: Scope) -> bool {
        let user = current.stored(Scope::User);
        let below_device = scope == Scope::Device;
        match self {
            Self::Relay(relay) => {
                let user = user.relay().filter(|_| below_device);
                user.unwrap_or(&DeckRelay::None) == relay
            }
            Self::Direct(on) => user.direct().filter(|_| below_device).unwrap_or(true) == *on,
        }
    }
}

/// `text` with `value` written to `scope` (rule 29c).
///
/// # Errors
///
/// [`SettingsError::Parse`] when `text` is not TOML (it is never written, rule 29b);
/// [`SettingsError::Invalid`] when the key is held in a form this edit cannot change.
pub fn write_setting(text: &str, scope: Scope, value: &Setting) -> Result<String, SettingsError> {
    let mut want: toml::Table = toml::from_str(text).map_err(|_| SettingsError::Parse)?;
    let current = DeckSettings::parse(text)?;
    let keep = !value.is_below(&current, scope);
    let key = format!("{}.{}", PATH.join("."), value.key());
    let line = keep.then(|| format!("{key} = {}", value.text()));
    let out = edit_lines(text, scope.table(), &key, line).unwrap_or_else(|| text.to_owned());
    set(
        &mut want,
        scope.table(),
        value.key(),
        keep.then(|| value.value()),
    )
    .ok_or(SettingsError::Invalid)?;
    let got: toml::Table = toml::from_str(&out).map_err(|_| SettingsError::Invalid)?;
    (pruned(got) == pruned(want))
        .then_some(out)
        .ok_or(SettingsError::Invalid)
}

/// `text` with the line of `key` under `[table]` set to `line`, or removed for `None`.
/// `None` when nothing changes.
fn edit_lines(text: &str, table: &str, key: &str, line: Option<String>) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let header = lines.iter().position(|l| header_of(l) == Some(table));
    let found = header.and_then(|h| {
        let section = lines.iter().enumerate().skip(h.saturating_add(1));
        section
            .take_while(|(_, l)| !l.trim_start().starts_with('['))
            .find(|(_, l)| key_of(l) == Some(key))
            .map(|(i, _)| i)
    });
    match (found, line, header) {
        (Some(i), Some(line), _) => *lines.get_mut(i)? = line,
        (Some(i), None, _) => drop(lines.remove(i)),
        (None, Some(line), Some(h)) => lines.insert(h.saturating_add(1), line),
        (None, Some(line), None) => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{table}]"));
            lines.push(line);
        }
        (None, None, _) => return None,
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Some(out)
}

/// The table a `[name]` header line opens, comment stripped; `None` for other lines.
fn header_of(line: &str) -> Option<&str> {
    let line = line.split_once('#').map_or(line, |(l, _)| l).trim();
    let name = line.strip_prefix('[')?.strip_suffix(']')?;
    (!name.starts_with('[')).then_some(name.trim())
}

/// The bare key of a `key = value` line.
fn key_of(line: &str) -> Option<&str> {
    line.split_once('=').map(|(key, _)| key.trim())
}

/// Sets `table[scope].lattice.connectivity[key]`, or removes it for `None`. `None` when a
/// value on that path is not a table.
fn set(table: &mut toml::Table, scope: &str, key: &str, value: Option<toml::Value>) -> Option<()> {
    let mut at = table;
    for name in std::iter::once(scope).chain(PATH) {
        let next = toml::Value::Table(toml::Table::new());
        at = at.entry(name).or_insert(next).as_table_mut()?;
    }
    match value {
        Some(value) => drop(at.insert(key.to_owned(), value)),
        None => drop(at.remove(key)),
    }
    Some(())
}

/// `table` without empty tables: a left `[user]` header holds no value.
fn pruned(table: toml::Table) -> toml::Table {
    table
        .into_iter()
        .filter_map(|(k, v)| match v {
            toml::Value::Table(t) => {
                let t = pruned(t);
                (!t.is_empty()).then_some((k, toml::Value::Table(t)))
            }
            other => Some((k, other)),
        })
        .collect()
}

#[cfg(test)]
mod tests;
