//! The live bindings: defaults plus the user's changes (SC-19).

use std::collections::BTreeMap;

use super::action::{Action, Group, Platform};
use super::chord::{Chord, Key, Mods, NamedKey};
use super::conflict::{Refusal, unbindable};

/// Pane-focus chords of IN-1, with whether each moves forward (SC-23).
pub(super) const PANE_FOCUS: [(Chord, bool); 2] = [
    (
        Chord {
            mods: Mods::ALT,
            key: Key::Named(NamedKey::Left),
        },
        false,
    ),
    (
        Chord {
            mods: Mods::ALT,
            key: Key::Named(NamedKey::Right),
        },
        true,
    ),
];

/// Command or Super chords of IN-1 whose actions are not built.
const UNBUILT: [(Mods, Key); 6] = [
    (Mods::CMD, Key::Char('k')),
    (Mods::CMD, Key::Char('d')),
    (Mods::CMD, Key::Char('w')),
    (Mods::CMD_SHIFT, Key::Char('t')),
    (Mods::CMD_SHIFT, Key::Char('d')),
    (Mods::CMD_SHIFT, Key::Named(NamedKey::Enter)),
];

/// Linux and Windows forms of the unbuilt chords (SC-25).
const UNBUILT_OTHER: [(Mods, Key); 6] = [
    (Mods::CTRL_SHIFT, Key::Char('k')),
    (Mods::CTRL_SHIFT, Key::Char('d')),
    (Mods::CTRL_SHIFT, Key::Char('w')),
    (Mods::CTRL_ALT_SHIFT, Key::Char('t')),
    (Mods::CTRL_ALT_SHIFT, Key::Char('d')),
    (Mods::CTRL_ALT_SHIFT, Key::Named(NamedKey::Enter)),
];

/// Whether the deck keeps `chord` though no action holds it, so programs
/// never receive it.
pub(super) fn is_reserved(chord: Chord, platform: Platform) -> bool {
    let chord = (chord.mods, chord.key);
    UNBUILT.contains(&chord) || (platform == Platform::Other && UNBUILT_OTHER.contains(&chord))
}

const OPTION_ENTRY: &str = "option_key";

/// What the macOS Option key does (SC-18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OptionKey {
    /// Option is the Alt modifier.
    #[default]
    Alt,
    /// Option composes characters.
    Text,
}

/// What a pressed chord does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resolved {
    /// A bound action other than `select_worker`.
    Action(Action),
    /// Worker slot, from zero.
    Worker(usize),
    /// Move pane focus (IN-1); not editable.
    PaneFocus {
        /// Next pane rather than previous.
        forward: bool,
    },
    /// Consumed without effect: an unbuilt chrome chord (IN-9) or the
    /// default of a rebound terminal action (SC-16).
    Swallow,
}

/// One stored entry that fell back to its default (SC-21).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    /// Stored name.
    pub name: String,
    /// Stable reason.
    pub reason: &'static str,
}

/// The deck's bindings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shortcuts {
    changed: BTreeMap<Action, Chord>,
    option: OptionKey,
}

impl Shortcuts {
    /// The chord bound to `action`.
    pub(crate) fn chord(&self, action: Action, platform: Platform) -> Chord {
        self.changed
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_chord(platform))
    }

    /// Whether `action` differs from its default.
    pub(crate) fn is_changed(&self, action: Action) -> bool {
        self.changed.contains_key(&action)
    }

    /// Whether anything differs from the defaults.
    pub(crate) fn any_changed(&self) -> bool {
        !self.changed.is_empty() || self.option != OptionKey::default()
    }

    /// The Option key setting.
    pub(crate) fn option_key(&self) -> OptionKey {
        self.option
    }

    /// Changes the Option key setting.
    pub(crate) fn set_option_key(&mut self, option: OptionKey) {
        self.option = option;
    }

    /// Binds `chord` to `action`; a default chord stores nothing.
    pub(crate) fn set(&mut self, action: Action, chord: Chord, platform: Platform) {
        if chord == action.default_chord(platform) {
            self.changed.remove(&action);
        } else {
            self.changed.insert(action, chord);
        }
    }

    /// Restores one default (SC-8).
    ///
    /// # Errors
    ///
    /// Another action holds the default (SC-9).
    pub(crate) fn reset(&mut self, action: Action, platform: Platform) -> Result<(), Refusal> {
        let held =
            default_forms(action, platform).find_map(|chord| self.holder(action, chord, platform));
        if let Some(holder) = held {
            return Err(Refusal::Held(holder));
        }
        self.changed.remove(&action);
        Ok(())
    }

    /// Restores every default (SC-8).
    pub(crate) fn reset_all(&mut self) {
        *self = Self::default();
    }

    /// Every chord that runs `action`: its binding, and the Super form of
    /// the macOS default while the binding is the default (SC-3).
    pub(super) fn effective(
        &self,
        action: Action,
        platform: Platform,
    ) -> impl Iterator<Item = Chord> {
        let bound = self.chord(action, platform);
        let extra = (!self.is_changed(action))
            .then(|| action.default_chord(Platform::Mac))
            .filter(|chord| *chord != bound);
        std::iter::once(bound).chain(extra)
    }

    /// What `pressed` does, if the deck takes it.
    pub(crate) fn resolve(&self, pressed: Chord, platform: Platform) -> Option<Resolved> {
        let bound = Action::ALL.into_iter().find(|action| {
            self.effective(*action, platform)
                .any(|chord| chord.overlaps(pressed))
        });
        if let Some(action) = bound {
            return Some(run(action, pressed));
        }
        let silenced = self.changed.keys().any(|action| {
            action.group() == Group::Terminal
                && default_forms(*action, platform).any(|chord| chord == pressed)
        });
        if silenced || is_reserved(pressed, platform) {
            return Some(Resolved::Swallow);
        }
        PANE_FOCUS
            .iter()
            .find(|(chord, _)| *chord == pressed)
            .map(|(_, forward)| Resolved::PaneFocus { forward: *forward })
    }

    /// The stored entries: only what differs from the defaults (SC-19).
    pub fn entries(&self) -> Vec<(&'static str, String)> {
        let mut entries: Vec<_> = self
            .changed
            .iter()
            .map(|(action, chord)| (action.id(), chord.to_string()))
            .collect();
        if self.option == OptionKey::Text {
            entries.push((OPTION_ENTRY, "text".to_owned()));
        }
        entries
    }

    /// Builds the bindings from stored entries, one default per bad entry.
    pub fn load(entries: &[(String, String)], platform: Platform) -> (Self, Vec<Rejected>) {
        let mut loaded = Self::default();
        let mut rejected = Vec::new();
        for (name, value) in entries {
            if let Err(reason) = loaded.load_entry(name, value, platform) {
                rejected.push(Rejected {
                    name: name.clone(),
                    reason,
                });
            }
        }
        // Conflicts are judged on the whole set, so a stored swap loads.
        while let Some(action) = loaded.conflicting(platform) {
            loaded.changed.remove(&action);
            rejected.push(Rejected {
                name: action.id().to_owned(),
                reason: "held by another action",
            });
        }
        (loaded, rejected)
    }

    fn load_entry(
        &mut self,
        name: &str,
        value: &str,
        platform: Platform,
    ) -> Result<(), &'static str> {
        if name == OPTION_ENTRY {
            self.option = match value {
                "alt" => OptionKey::Alt,
                "text" => OptionKey::Text,
                _ => return Err("invalid value"),
            };
            return Ok(());
        }
        let action = Action::from_id(name).ok_or("unknown action")?;
        let chord = Chord::parse(value).map_err(|_| "invalid chord")?;
        if unbindable(action, chord).is_some() {
            return Err("chord not allowed");
        }
        self.set(action, chord, platform);
        Ok(())
    }

    /// The last changed action whose chord another action also holds.
    fn conflicting(&self, platform: Platform) -> Option<Action> {
        self.changed
            .iter()
            .rev()
            .find(|(action, chord)| self.holder(**action, **chord, platform).is_some())
            .map(|(action, _)| *action)
    }
}

/// The default chord of `action` and its Super form.
fn default_forms(action: Action, platform: Platform) -> impl Iterator<Item = Chord> {
    let default = action.default_chord(platform);
    let extra = Some(action.default_chord(Platform::Mac)).filter(|chord| *chord != default);
    std::iter::once(default).chain(extra)
}

fn run(action: Action, pressed: Chord) -> Resolved {
    match (action, pressed.key) {
        (Action::SelectWorker, Key::Char(digit)) => digit
            .to_digit(10)
            .and_then(|digit| usize::try_from(digit).ok())
            .and_then(|digit| digit.checked_sub(1))
            .map_or(Resolved::Swallow, Resolved::Worker),
        _ => Resolved::Action(action),
    }
}
