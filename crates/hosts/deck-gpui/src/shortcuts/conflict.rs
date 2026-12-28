//! The conflict table of `11-shortcuts.md`: the first matching row decides.

use super::action::{Action, Platform};
use super::bindings::{PANE_FOCUS, Shortcuts, is_reserved};
use super::chord::{Chord, Key, Mods, NamedKey};

/// Why a chord cannot be bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Typing keys: needs Ctrl, Alt, or Command.
    Typing,
    /// `Ctrl+C`, `Ctrl+D`, or `Ctrl+Z`.
    Control,
    /// Held by the named action.
    Held(&'static str),
    /// `select_worker` needs modifiers with a digit.
    NeedsDigit,
}

/// Outcome of binding a chord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Cannot be bound.
    Refused(Refusal),
    /// Programs stop receiving it: confirm first.
    Warning,
    /// Saved at once.
    Saved,
}

impl Shortcuts {
    /// Judges `chord` for `action`.
    pub(crate) fn check(&self, action: Action, chord: Chord, platform: Platform) -> Verdict {
        if let Some(refusal) = unbindable(action, chord) {
            return Verdict::Refused(refusal);
        }
        if let Some(holder) = self.holder(action, chord, platform) {
            return Verdict::Refused(Refusal::Held(holder));
        }
        if !chord.mods.cmd && !is_default(chord) && !is_reserved(chord, platform) {
            return Verdict::Warning;
        }
        Verdict::Saved
    }

    /// Name of the other action that `chord` already runs.
    pub(super) fn holder(
        &self,
        action: Action,
        chord: Chord,
        platform: Platform,
    ) -> Option<&'static str> {
        if PANE_FOCUS.iter().any(|(held, _)| chord.overlaps(*held)) {
            return Some("Move pane focus");
        }
        if platform == Platform::Mac && is_menu_chord(chord) {
            return Some("the menu bar");
        }
        Action::ALL
            .into_iter()
            .filter(|other| *other != action)
            .find(|other| {
                self.effective(*other, platform)
                    .any(|held| chord.overlaps(held))
            })
            .map(Action::name)
    }
}

/// Whether the macOS menu bar holds `chord` (SC-29).
fn is_menu_chord(chord: Chord) -> bool {
    match chord.key {
        Key::Char('q' | 'm') => chord.mods == Mods::CMD,
        Key::Char('f') => {
            chord.mods
                == Mods {
                    ctrl: true,
                    ..Mods::CMD
                }
        }
        _ => false,
    }
}

/// The table rows that refuse a chord whatever else is bound.
pub(super) fn unbindable(action: Action, chord: Chord) -> Option<Refusal> {
    let mods = chord.mods;
    if (chord.key == Key::Digits) != (action == Action::SelectWorker) {
        return Some(Refusal::NeedsDigit);
    }
    let typing = matches!(
        chord.key,
        Key::Char(_) | Key::Digits | Key::Named(NamedKey::Space)
    );
    let editing = matches!(
        chord.key,
        Key::Named(
            NamedKey::Enter
                | NamedKey::Tab
                | NamedKey::Escape
                | NamedKey::Backspace
                | NamedKey::Up
                | NamedKey::Down
                | NamedKey::Left
                | NamedKey::Right
        )
    );
    // `Shift+Tab` moves focus back, as `Tab` moves it on.
    let back_tab = mods == Mods::SHIFT && chord.key == Key::Named(NamedKey::Tab);
    if (typing && !(mods.ctrl || mods.alt || mods.cmd))
        || (editing && mods == Mods::NONE)
        || back_tab
    {
        return Some(Refusal::Typing);
    }
    if mods == Mods::CTRL && matches!(chord.key, Key::Char('c' | 'd' | 'z')) {
        return Some(Refusal::Control);
    }
    None
}

/// Whether `chord` is a default of either column of the table (SC-10).
fn is_default(chord: Chord) -> bool {
    Action::ALL.into_iter().any(|action| {
        [Platform::Mac, Platform::Other]
            .into_iter()
            .any(|platform| action.default_chord(platform) == chord)
    })
}
