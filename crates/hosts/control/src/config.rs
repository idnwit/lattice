//! `worker/config.toml`: keys, validation, and the file text (specs/features/settings.md,
//! Worker config).

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;

use crate::relay::RelayAddr;

/// A worker config key (specs/features/settings.md, Worker config table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// `relay.addr`: home relay URL or `none`.
    RelayAddr,
    /// `listen.addr`: UDP listen address.
    ListenAddr,
    /// `name`: worker name.
    Name,
}

impl Key {
    /// Every key, in the order `lattice config list` prints them.
    pub const ALL: [Self; 3] = [Self::RelayAddr, Self::ListenAddr, Self::Name];

    /// The dotted key name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RelayAddr => "relay.addr",
            Self::ListenAddr => "listen.addr",
            Self::Name => "name",
        }
    }

    /// The form a value must take: the reason of [`ConfigError::InvalidValue`]
    /// (specs/features/settings.md, rules 29 and 46).
    fn expected(self) -> &'static str {
        match self {
            Self::RelayAddr => "none or udp://<host>:<port>, host in lower case",
            Self::ListenAddr => "<ip>:<port>",
            Self::Name => "a non-blank name without control characters",
        }
    }
}

impl FromStr for Key {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, ConfigError> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| ConfigError::UnknownKey(s.to_owned()))
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A config file, value, or key was refused (specs/features/settings.md, rule 46).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The text is not TOML.
    #[error("config.parse: {0}")]
    Parse(String),
    /// A key without a schema: the name as given.
    #[error("config.unknown_key: {0}")]
    UnknownKey(String),
    /// A value that fails its key's rule.
    #[error("config.invalid_value: {0}: expected {exp}", exp = .0.expected())]
    InvalidValue(Key),
    /// `ConfigReplace`: the file no longer has `base_hash` (rule 45).
    #[error("config.conflict: the file changed since it was read")]
    Conflict,
    /// Reading or writing the file failed. TBD: the spec names no code for this; which?
    #[error("config.io: {0}")]
    Io(String),
}

impl ConfigError {
    /// Stable code for the CLI, logs and `Failed{code}`.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Parse(_) => "config.parse",
            Self::UnknownKey(_) => "config.unknown_key",
            Self::InvalidValue(_) => "config.invalid_value",
            Self::Conflict => "config.conflict",
            Self::Io(_) => "config.io",
        }
    }
}

/// The keys one layer sets: the file, the environment, or the flags. Every value is
/// valid; an absent key falls to the next layer (rule 33).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigFile {
    relay_addr: Option<RelayAddr>,
    listen_addr: Option<SocketAddr>,
    name: Option<String>,
}

impl ConfigFile {
    /// Parses `config.toml` text. Empty text is a file that sets nothing.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Parse`] for text that is not TOML, [`ConfigError::UnknownKey`] for
    /// any key outside the table, [`ConfigError::InvalidValue`] for a value of the wrong
    /// type or shape.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let table: toml::Table =
            toml::from_str(text).map_err(|e| ConfigError::Parse(e.message().to_owned()))?;
        let mut file = Self::default();
        for (name, value) in &table {
            match (name.as_str(), value) {
                ("relay" | "listen", toml::Value::Table(inner)) => {
                    for (sub, value) in inner {
                        file.set_toml(&format!("{name}.{sub}"), value)?;
                    }
                }
                _ => file.set_toml(name, value)?,
            }
        }
        Ok(file)
    }

    fn set_toml(&mut self, name: &str, value: &toml::Value) -> Result<(), ConfigError> {
        // D65 (specs/features/settings.md, rule 31b): the relay id pin is gone. Old lines are read
        // and ignored, and the next write drops them.
        if matches!(name, "relay.id" | "relay.pinned_for") {
            return Ok(());
        }
        let key: Key = name.parse()?;
        let text = value.as_str().ok_or(ConfigError::InvalidValue(key))?;
        self.set(key, text)
    }

    /// Validates `value` and stores it under `key`.
    ///
    /// # Errors
    ///
    /// [`ConfigError::InvalidValue`] when `value` fails the key's rule; `self` is unchanged.
    pub fn set(&mut self, key: Key, value: &str) -> Result<(), ConfigError> {
        let bad = ConfigError::InvalidValue(key);
        match key {
            Key::RelayAddr => self.relay_addr = Some(value.parse().map_err(|_| bad)?),
            Key::ListenAddr => self.listen_addr = Some(value.parse().map_err(|_| bad)?),
            Key::Name => self.name = Some(valid_name(value).ok_or(bad)?),
        }
        Ok(())
    }

    /// Removes `key`.
    pub fn reset(&mut self, key: Key) {
        match key {
            Key::RelayAddr => self.relay_addr = None,
            Key::ListenAddr => self.listen_addr = None,
            Key::Name => self.name = None,
        }
    }

    /// The value of `key` in text form, when this layer sets it.
    pub fn get(&self, key: Key) -> Option<String> {
        match key {
            Key::RelayAddr => self.relay_addr.as_ref().map(ToString::to_string),
            Key::ListenAddr => self.listen_addr.as_ref().map(ToString::to_string),
            Key::Name => self.name.clone(),
        }
    }

    pub(crate) fn relay_addr(&self) -> Option<&RelayAddr> {
        self.relay_addr.as_ref()
    }

    pub(crate) fn listen_addr(&self) -> Option<SocketAddr> {
        self.listen_addr
    }

    pub(crate) fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The file text: `name` first, then the `[relay]` and `[listen]` tables.
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        if let Some(name) = &self.name {
            line(&mut out, "name", name);
        }
        for (table, keys) in [
            ("relay", &[Key::RelayAddr][..]),
            ("listen", &[Key::ListenAddr][..]),
        ] {
            let set: Vec<(Key, String)> = keys
                .iter()
                .filter_map(|k| Some((*k, self.get(*k)?)))
                .collect();
            if set.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("[{table}]\n"));
            for (key, value) in set {
                let short = key.as_str().rsplit('.').next().unwrap_or(key.as_str());
                line(&mut out, short, &value);
            }
        }
        out
    }
}

/// `key = "value"` with TOML basic-string escapes.
fn line(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = \"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push_str("\"\n");
}

/// A worker name: not empty, no control characters.
///
/// TBD: the spec sets no rule for `name` (length, characters). Which one?
fn valid_name(value: &str) -> Option<String> {
    let ok = !value.trim().is_empty() && !value.chars().any(char::is_control);
    ok.then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "3b6a27bcceb6a42d62a3a8d02a6f0d73653215771de243a63ac048a18b59da29";

    #[test]
    fn the_spec_example_parses_and_roundtrips() {
        let text = "name = \"build-01\"\n\n[relay]\naddr = \"udp://relay.example.com:7400\"\n\n\
                    [listen]\naddr = \"0.0.0.0:7441\"\n";
        let file = ConfigFile::parse(text).unwrap();
        assert_eq!(file.get(Key::Name).as_deref(), Some("build-01"));
        assert_eq!(file.to_toml(), text);
        assert_eq!(ConfigFile::parse(&file.to_toml()).unwrap(), file);
    }

    /// D65, specs/features/settings.md rule 31b: `relay.id` and `relay.pinned_for` lines of an old
    /// file are ignored on read, and gone from the next write.
    #[test]
    fn old_pin_lines_are_ignored_on_read() {
        let old = format!(
            "[relay]\naddr = \"udp://relay.example.com:7400\"\nid = \"{ID}\"\n\
             pinned_for = \"relay.example.com:7400\"\n"
        );
        let file = ConfigFile::parse(&old).unwrap();
        assert_eq!(
            file.get(Key::RelayAddr).as_deref(),
            Some("udp://relay.example.com:7400")
        );
        assert_eq!(
            file.to_toml(),
            "[relay]\naddr = \"udp://relay.example.com:7400\"\n"
        );
        for gone in ["relay.id", "relay.pinned_for"] {
            assert_eq!(
                gone.parse::<Key>(),
                Err(ConfigError::UnknownKey(gone.to_owned()))
            );
        }
    }

    /// D65, rule 38: a URL with `<id>@` is `config.invalid_value`, in the file and on `set`.
    #[test]
    fn a_relay_url_with_an_id_is_an_invalid_value() {
        let url = format!("udp://{ID}@relay.example.com:7400");
        let err = ConfigFile::default().set(Key::RelayAddr, &url).unwrap_err();
        assert_eq!(err, ConfigError::InvalidValue(Key::RelayAddr));
        assert_eq!(err.code(), "config.invalid_value");
        let file = format!("[relay]\naddr = \"{url}\"\n");
        let got = ConfigFile::parse(&file).unwrap_err();
        assert_eq!(got.code(), "config.invalid_value");
    }

    #[test]
    fn an_empty_file_sets_nothing() {
        let file = ConfigFile::parse("").unwrap();
        assert_eq!(file, ConfigFile::default());
        assert_eq!(file.to_toml(), "");
    }

    #[test]
    fn bad_files_fail_with_their_code() {
        let cases = [
            ("name = ", "config.parse"),
            ("color = \"red\"", "config.unknown_key"),
            ("[relay]\nport = \"1\"", "config.unknown_key"),
            ("[gui]\naddr = \"1\"", "config.unknown_key"),
            ("relay = \"none\"", "config.unknown_key"),
            ("name = 3", "config.invalid_value"),
            (
                "[listen]\naddr = \"localhost:7441\"",
                "config.invalid_value",
            ),
            (
                "[relay]\naddr = \"udp://Relay.example.com:7400\"",
                "config.invalid_value",
            ),
        ];
        for (text, want) in cases {
            let got = ConfigFile::parse(text).unwrap_err();
            assert_eq!(got.code(), want, "case={text:?}");
        }
    }

    #[test]
    fn a_failed_set_leaves_the_file_unchanged() {
        let mut file = ConfigFile::default();
        file.set(Key::RelayAddr, "none").unwrap();
        let before = file.clone();
        let err = file.set(Key::RelayAddr, "udp://bad_host:1").unwrap_err();
        assert_eq!(err, ConfigError::InvalidValue(Key::RelayAddr));
        assert_eq!(file, before);
        assert_eq!(
            "nope".parse::<Key>(),
            Err(ConfigError::UnknownKey("nope".to_owned()))
        );
    }

    /// specs/features/settings.md, rule 46: one line names the code, the key, and the expected form.
    #[test]
    fn errors_name_the_key_and_the_expected_form() {
        let cases = [
            (
                ConfigFile::default().set(Key::RelayAddr, "udp://Relay.example.com:7400"),
                "config.invalid_value: relay.addr: expected none or udp://<host>:<port>, host in lower case",
            ),
            (
                ConfigFile::default().set(Key::ListenAddr, "nope"),
                "config.invalid_value: listen.addr: expected <ip>:<port>",
            ),
            (
                ConfigFile::default().set(Key::Name, " "),
                "config.invalid_value: name: expected a non-blank name without control characters",
            ),
            (
                "foo.bar".parse::<Key>().map(drop),
                "config.unknown_key: foo.bar",
            ),
            (
                ConfigFile::parse("[relay]\nport = \"1\"").map(drop),
                "config.unknown_key: relay.port",
            ),
            (
                ConfigFile::parse("name = 3").map(drop),
                "config.invalid_value: name: expected a non-blank name without control characters",
            ),
        ];
        for (got, want) in cases {
            assert_eq!(got.unwrap_err().to_string(), want);
        }
    }

    #[test]
    fn names_are_escaped_in_the_file() {
        let mut file = ConfigFile::default();
        file.set(Key::Name, "a \"quoted\" \\ name").unwrap();
        let back = ConfigFile::parse(&file.to_toml()).unwrap();
        assert_eq!(back, file);
        assert!(file.set(Key::Name, "  ").is_err(), "blank name");
        assert!(file.set(Key::Name, "a\nb").is_err(), "control character");
    }
}
