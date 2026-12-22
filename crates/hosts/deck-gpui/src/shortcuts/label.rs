//! Visible chord labels for the running platform (IN-24, SC-17).

use super::action::Platform;
use super::chord::{Chord, Key, NamedKey};

impl Chord {
    /// macOS glyphs (`⌘⇧W`) or words (`Ctrl+Shift+W`).
    pub(crate) fn label(self, platform: Platform) -> String {
        let mac = platform == Platform::Mac;
        let mods = self.mods;
        let parts = if mac {
            [
                (mods.ctrl, "⌃"),
                (mods.alt, "⌥"),
                (mods.cmd, "⌘"),
                (mods.shift, "⇧"),
            ]
        } else {
            [
                (mods.ctrl, "Ctrl+"),
                (mods.alt, "Alt+"),
                (mods.shift, "Shift+"),
                (mods.cmd, "Super+"),
            ]
        };
        let mut label: String = parts
            .iter()
            .filter_map(|(held, text)| held.then_some(*text))
            .collect();
        label.push_str(&key_label(self.key, mac));
        label
    }
}

fn key_label(key: Key, mac: bool) -> String {
    match key {
        Key::Char(c) => c.to_uppercase().collect(),
        Key::Named(named) => named_label(named, mac).to_owned(),
        Key::F(number) => format!("F{number}"),
        Key::Digits => "1–9".to_owned(),
    }
}

fn named_label(named: NamedKey, mac: bool) -> &'static str {
    let (glyph, word) = match named {
        NamedKey::Enter => ("↵", "Enter"),
        NamedKey::Left => ("←", "Left"),
        NamedKey::Right => ("→", "Right"),
        NamedKey::Up => ("↑", "Up"),
        NamedKey::Down => ("↓", "Down"),
        NamedKey::Tab => ("Tab", "Tab"),
        NamedKey::Escape => ("Esc", "Esc"),
        NamedKey::Backspace => ("⌫", "Backspace"),
        NamedKey::Delete => ("Delete", "Delete"),
        NamedKey::Insert => ("Insert", "Insert"),
        NamedKey::Home => ("Home", "Home"),
        NamedKey::End => ("End", "End"),
        NamedKey::PageUp => ("PageUp", "PageUp"),
        NamedKey::PageDown => ("PageDown", "PageDown"),
        NamedKey::Space => ("Space", "Space"),
    };
    if mac { glyph } else { word }
}
