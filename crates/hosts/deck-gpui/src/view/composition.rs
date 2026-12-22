//! Pure input-method text handling of `docs/specs/ui/13-input-methods.md`:
//! the composing text and how committed text becomes keys or draft text.

use icu_normalizer::DecomposingNormalizerBorrowed;
use std::ops::Range;

use gpui::Keystroke;
use lattice_input_events::KeyName;

/// Text an input method is still composing; never empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Composition {
    text: String,
    /// Selection inside `text`, in UTF-16 code units.
    selected: Range<usize>,
}

impl Composition {
    /// Applies one composing update to `previous`: `range` of it, or all of
    /// it, becomes `new`. `None` when nothing is left to compose (IME-12).
    pub(crate) fn update(
        previous: Option<&Self>,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
    ) -> Option<Self> {
        let old = previous.map_or("", Self::text);
        let replaced = range.map_or(0..old.len(), |range| byte_range(old, range));
        let inserted_at = old[..replaced.start].encode_utf16().count();
        let mut text = old.to_owned();
        text.replace_range(replaced, new);
        if text.is_empty() {
            return None;
        }
        let new_len = new.encode_utf16().count();
        // The platform's selection is relative to the inserted text.
        let selected = selected.unwrap_or(new_len..new_len);
        let end = inserted_at + selected.end.min(new_len);
        let start = (inserted_at + selected.start).min(end);
        Some(Self {
            text,
            selected: start..end,
        })
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn len_utf16(&self) -> usize {
        self.text.encode_utf16().count()
    }

    pub(crate) fn selected(&self) -> Range<usize> {
        self.selected.clone()
    }

    /// The text of the UTF-16 `range`, clamped to the composition.
    pub(crate) fn slice(&self, range: Range<usize>) -> String {
        self.text[byte_range(&self.text, range)].to_owned()
    }
}

/// The byte range of the UTF-16 `range` of `text`, clamped to it.
fn byte_range(text: &str, range: Range<usize>) -> Range<usize> {
    let byte_at = |units: usize| {
        let mut seen = 0;
        text.char_indices()
            .find(|(_, scalar)| {
                let found = seen >= units;
                seen += scalar.len_utf16();
                found
            })
            .map_or(text.len(), |(index, _)| index)
    };
    let start = byte_at(range.start);
    start..byte_at(range.end).max(start)
}

/// What a dead key shows while it composes, as GPUI's Linux backends name it.
pub(crate) fn is_dead_accent(text: &str) -> bool {
    const ACCENTS: &[&str] = &[
        "`",
        "\u{b4}",
        "^",
        "~",
        "\u{af}",
        "\u{2d8}",
        "\u{2d9}",
        "\u{a8}",
        "\u{2da}",
        "\u{2dd}",
        "\u{2c7}",
        "\u{b8}",
        "\u{2db}",
        "\u{345}",
        "\u{3099}",
        "\u{309a}",
        "\u{323}\u{323}",
        "\u{321}",
        "\u{31b}",
        "\u{336}\u{336}",
        "\u{313}\u{313}",
        "\u{2bd}",
        "\u{30f}",
        "\u{2f3}",
        "\u{331}",
        "\u{a788}",
        "\u{330}",
        "\u{32e}",
        "\u{324}",
        "\u{32f}",
        "\u{326}",
        "\u{259}",
        "\u{18f}",
    ];
    ACCENTS.contains(&text)
}

/// The keys a terminal receives for committed `text` (IME-4, IME-6).
pub(crate) fn commit_keys(text: &str) -> Vec<KeyName> {
    text.chars()
        .filter_map(|scalar| match scalar {
            '\n' | '\r' => Some(KeyName::Enter),
            '\t' => Some(KeyName::Tab),
            scalar if scalar.is_control() => None,
            scalar => Some(KeyName::Character(scalar.to_string())),
        })
        .collect()
}

/// What a text field appends for committed `text` (IME-7).
pub(crate) fn draft_text(text: &str) -> String {
    text.chars().filter(|scalar| !scalar.is_control()).collect()
}

/// The text `keystroke` types when no `ctrl`, `alt`, `meta`, or `fn` is held.
pub(crate) fn text_key(keystroke: &Keystroke) -> Option<&str> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.function {
        return None;
    }
    keystroke
        .key_char
        .as_deref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

/// The key behind a chord that may have composed with a dead key into
/// `composed`, which the platform names `name`; `None` when neither tells which
/// key was pressed (IME-24).
///
/// xkb names many composed letters by code point only (`U0107`), so the letter
/// comes from the canonical decomposition of the composed character.
pub(crate) fn composed_base(name: &str, composed: &str) -> Option<String> {
    if name == "space" || name.chars().count() == 1 {
        return Some(name.to_owned());
    }
    // In the compose table only `Space` composes these from a dead key.
    if matches!(composed, "'" | "\"") {
        return Some("space".to_owned());
    }
    if composed.chars().count() != 1 {
        return None;
    }
    let decomposed = DecomposingNormalizerBorrowed::new_nfd().normalize(composed);
    let letter = decomposed
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)?;
    Some(letter.to_ascii_lowercase().to_string())
}

#[cfg(test)]
#[path = "composition_tests.rs"]
mod tests;
