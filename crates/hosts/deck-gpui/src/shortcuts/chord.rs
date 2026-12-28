//! A chord and its stored text form, such as `ctrl+shift+t`.

use std::fmt;

/// Modifier set of a chord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mods {
    /// Control.
    pub(crate) ctrl: bool,
    /// Alt, Option on macOS.
    pub(crate) alt: bool,
    /// Shift.
    pub(crate) shift: bool,
    /// Command on macOS, Super elsewhere.
    pub(crate) cmd: bool,
}

impl Mods {
    const fn of(ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            cmd,
        }
    }

    /// No modifier.
    pub(crate) const NONE: Self = Self::of(false, false, false, false);
    /// Control.
    pub(crate) const CTRL: Self = Self::of(true, false, false, false);
    /// Alt.
    pub(crate) const ALT: Self = Self::of(false, true, false, false);
    /// Shift.
    pub(crate) const SHIFT: Self = Self::of(false, false, true, false);
    /// Command or Super.
    pub(crate) const CMD: Self = Self::of(false, false, false, true);
    /// Command and Shift.
    pub(crate) const CMD_SHIFT: Self = Self::of(false, false, true, true);
    /// Command and Alt.
    pub(crate) const CMD_ALT: Self = Self::of(false, true, false, true);
    /// Control and Shift.
    pub(crate) const CTRL_SHIFT: Self = Self::of(true, false, true, false);
    /// Control, Alt, and Shift.
    pub(crate) const CTRL_ALT_SHIFT: Self = Self::of(true, true, true, false);
}

/// Keys that do not type one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs, reason = "variant names are the key names")]
pub(crate) enum NamedKey {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Insert,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Space,
}

/// The non-modifier part of a chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// A lowercase printable character other than space.
    Char(char),
    /// A named key.
    Named(NamedKey),
    /// A function key, `F1` to `F24`.
    F(u8),
    /// The nine digits of `select_worker` (SC-4).
    Digits,
}

/// Modifiers and key of one shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chord {
    /// Modifiers.
    pub(crate) mods: Mods,
    /// Key.
    pub(crate) key: Key,
}

/// The stored text is not a chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChordError;

impl fmt::Display for ChordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a chord")
    }
}

impl std::error::Error for ChordError {}

const NAMED: [(&str, NamedKey); 15] = [
    ("enter", NamedKey::Enter),
    ("tab", NamedKey::Tab),
    ("escape", NamedKey::Escape),
    ("backspace", NamedKey::Backspace),
    ("delete", NamedKey::Delete),
    ("insert", NamedKey::Insert),
    ("up", NamedKey::Up),
    ("down", NamedKey::Down),
    ("left", NamedKey::Left),
    ("right", NamedKey::Right),
    ("home", NamedKey::Home),
    ("end", NamedKey::End),
    ("pageup", NamedKey::PageUp),
    ("pagedown", NamedKey::PageDown),
    ("space", NamedKey::Space),
];

/// Highest function key a chord names.
const MAX_FUNCTION_KEY: u8 = 24;

impl Key {
    /// The key of a lowercase key name or single character.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        if name == "plus" {
            return Some(Self::Char('+'));
        }
        if name == "1-9" {
            return Some(Self::Digits);
        }
        if let Some((_, named)) = NAMED.iter().find(|(text, _)| *text == name) {
            return Some(Self::Named(*named));
        }
        let mut chars = name.chars();
        let first = chars.next()?;
        if chars.next().is_none() {
            return (!first.is_whitespace() && !first.is_control()).then_some(Self::Char(first));
        }
        let number = name.strip_prefix('f')?.parse::<u8>().ok()?;
        (1..=MAX_FUNCTION_KEY)
            .contains(&number)
            .then_some(Self::F(number))
    }

    fn name(self) -> String {
        match self {
            Self::Char('+') => "plus".to_owned(),
            Self::Char(c) => c.to_string(),
            Self::Named(named) => NAMED
                .iter()
                .find(|(_, key)| *key == named)
                .map_or_else(String::new, |(text, _)| (*text).to_owned()),
            Self::F(number) => format!("f{number}"),
            Self::Digits => "1-9".to_owned(),
        }
    }

    fn is_slot_digit(self) -> bool {
        matches!(self, Self::Char('1'..='9'))
    }
}

impl Chord {
    /// Parses the stored form.
    ///
    /// # Errors
    ///
    /// Unknown, repeated, or missing parts.
    pub(crate) fn parse(text: &str) -> Result<Self, ChordError> {
        let mut parts = text.split('+').rev();
        // Lowercase one scalar at a time, so a single-character key stays one.
        let name: String = parts
            .next()
            .unwrap_or_default()
            .chars()
            .flat_map(char::to_lowercase)
            .collect();
        let key = Key::from_name(&name).ok_or(ChordError)?;
        let mut mods = Mods::NONE;
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" => &mut mods.ctrl,
                "alt" => &mut mods.alt,
                "shift" => &mut mods.shift,
                "super" | "cmd" => &mut mods.cmd,
                _ => return Err(ChordError),
            };
            if std::mem::replace(flag, true) {
                return Err(ChordError);
            }
        }
        Ok(Self { mods, key })
    }

    /// Whether one key press can match both chords.
    pub(crate) fn overlaps(self, other: Self) -> bool {
        self.mods == other.mods
            && (self.key == other.key
                || (self.key == Key::Digits && other.key.is_slot_digit())
                || (other.key == Key::Digits && self.key.is_slot_digit()))
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mods = [
            (self.mods.ctrl, "ctrl+"),
            (self.mods.alt, "alt+"),
            (self.mods.shift, "shift+"),
            (self.mods.cmd, "super+"),
        ];
        for (held, text) in mods {
            if held {
                f.write_str(text)?;
            }
        }
        f.write_str(&self.key.name())
    }
}
