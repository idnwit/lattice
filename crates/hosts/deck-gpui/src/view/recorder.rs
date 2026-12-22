//! Device-local shortcut editing: the live bindings and the recorder of the
//! Keyboard page (`11-shortcuts.md` › Editing).

use std::rc::Rc;

use gpui::{Context, Keystroke, Window};

use super::DeckView;
use super::terminal_input::chord_of;
use crate::render::settings::{SettingsScope, SettingsSection};
use crate::shortcuts::{Action, Chord, OptionKey, Platform, Refusal, Shortcuts, Verdict};

/// Focus scope of the chord chip while a row is being edited.
pub(crate) const RECORDER_SCOPE: &str = "chrome:shortcut-recorder";
/// Focus scope of the recorder's `Cancel`.
pub(crate) const CANCEL_SCOPE: &str = "chrome:shortcut-cancel";
/// Focus scope of the warning's `Use anyway`.
pub(crate) const USE_SCOPE: &str = "chrome:shortcut-use";

/// Persists changed bindings; `false` when the write failed (SC-20).
pub type ShortcutStore = Rc<dyn Fn(&Shortcuts) -> bool>;

/// Selector of one row's `Change` button.
pub(crate) fn change_scope(action: Action) -> String {
    format!("chrome:shortcut-change:{}", action.id())
}

/// Selector of one row's `Reset` button.
pub(crate) fn reset_scope(action: Action) -> String {
    format!("chrome:shortcut-reset:{}", action.id())
}

/// Editing state of one row; an absent recorder is idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Waiting for a chord.
    Recording,
    /// Programs would stop receiving the chord.
    Warning(Chord),
    /// The chord cannot be bound.
    Refused(Chord, Refusal),
}

/// The row being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Recorder {
    pub(crate) action: Action,
    pub(crate) phase: Phase,
}

/// Bindings plus editing state of the deck view.
#[derive(Default)]
pub(crate) struct KeyboardState {
    pub(crate) shortcuts: Shortcuts,
    store: Option<ShortcutStore>,
    pub(crate) recorder: Option<Recorder>,
    /// Scope to focus once the next frame renders it.
    focus: Option<String>,
    /// The last write failed.
    pub(crate) not_saved: bool,
}

impl DeckView {
    /// Uses the bindings loaded at start and reports every change to `store`.
    #[must_use]
    pub fn with_shortcuts(mut self, shortcuts: Shortcuts, store: ShortcutStore) -> Self {
        self.keys.shortcuts = shortcuts;
        self.keys.store = Some(store);
        self
    }

    #[cfg(test)]
    pub(crate) fn set_shortcut_store(&mut self, store: ShortcutStore) {
        self.keys.store = Some(store);
    }

    /// The live bindings.
    pub(crate) fn shortcuts(&self) -> &Shortcuts {
        &self.keys.shortcuts
    }

    /// Starts recording a chord for `action`.
    pub(crate) fn start_recording(&mut self, action: Action, cx: &mut Context<Self>) {
        self.edit_row(action, Phase::Recording, RECORDER_SCOPE, cx);
    }

    fn edit_row(&mut self, action: Action, phase: Phase, focus: &str, cx: &mut Context<Self>) {
        self.keys.recorder = Some(Recorder { action, phase });
        self.keys.focus = Some(focus.to_owned());
        cx.notify();
    }

    /// Takes a key press while a row is being edited, so it runs nothing
    /// (SC-6). Keys that drive the row's own buttons are left alone.
    pub(crate) fn record_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(recorder) = self.keys.recorder else {
            return false;
        };
        let modifiers = &keystroke.modifiers;
        let plain = !modifiers.modified();
        let key = keystroke.key.as_str();
        if plain && key == "escape" {
            self.cancel_recording(cx);
            return true;
        }
        if recorder.phase != Phase::Recording {
            let tabbing =
                key == "tab" && !(modifiers.control || modifiers.alt || modifiers.platform);
            if tabbing {
                self.tab_recorder(recorder.phase, modifiers.shift, window, cx);
                return true;
            }
            let on_button = self
                .inputs
                .focused_scope(window)
                .is_some_and(|scope| scope == CANCEL_SCOPE || scope == USE_SCOPE);
            if plain && on_button && (key == "enter" || key == "space") {
                return false;
            }
        }
        if !matches!(recorder.phase, Phase::Warning(_))
            && let Some(chord) = chord_of(keystroke, self.held_keys(cx))
        {
            self.judge_chord(recorder.action, chord, cx);
        }
        true
    }

    fn tab_recorder(
        &mut self,
        phase: Phase,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = if matches!(phase, Phase::Warning(_)) {
            [CANCEL_SCOPE, USE_SCOPE]
        } else {
            [RECORDER_SCOPE, CANCEL_SCOPE]
        };
        self.cycle_focus_scopes(&scopes, backward, window, cx);
    }

    /// Applies the conflict table to a recorded chord.
    fn judge_chord(&mut self, action: Action, chord: Chord, cx: &mut Context<Self>) {
        let platform = Platform::from_mac(cx.platform_info().is_mac());
        match self.keys.shortcuts.check(action, chord, platform) {
            Verdict::Saved => self.bind(action, chord, cx),
            Verdict::Warning => {
                self.edit_row(action, Phase::Warning(chord), CANCEL_SCOPE, cx);
            }
            Verdict::Refused(refusal) => {
                let phase = Phase::Refused(chord, refusal);
                self.edit_row(action, phase, RECORDER_SCOPE, cx);
            }
        }
    }

    fn bind(&mut self, action: Action, chord: Chord, cx: &mut Context<Self>) {
        let platform = Platform::from_mac(cx.platform_info().is_mac());
        self.keys.shortcuts.set(action, chord, platform);
        self.save_shortcuts(cx);
        self.leave_row(action, cx);
    }

    /// Binds the chord the user was warned about.
    pub(crate) fn use_warned_chord(&mut self, cx: &mut Context<Self>) {
        if let Some(Recorder {
            action,
            phase: Phase::Warning(chord),
        }) = self.keys.recorder
        {
            self.bind(action, chord, cx);
        }
    }

    /// Leaves the edited row without a change.
    pub(crate) fn cancel_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(recorder) = self.keys.recorder {
            self.leave_row(recorder.action, cx);
        }
    }

    fn leave_row(&mut self, action: Action, cx: &mut Context<Self>) {
        self.keys.recorder = None;
        self.keys.focus = Some(change_scope(action));
        cx.notify();
    }

    /// Restores one default, or says which action holds it (SC-9).
    pub(crate) fn reset_shortcut(&mut self, action: Action, cx: &mut Context<Self>) {
        let platform = Platform::from_mac(cx.platform_info().is_mac());
        match self.keys.shortcuts.reset(action, platform) {
            Ok(()) => {
                self.save_shortcuts(cx);
                self.leave_row(action, cx);
            }
            Err(refusal) => {
                let phase = Phase::Refused(action.default_chord(platform), refusal);
                self.edit_row(action, phase, RECORDER_SCOPE, cx);
            }
        }
    }

    /// Restores every default (SC-8).
    pub(crate) fn reset_all_shortcuts(&mut self, cx: &mut Context<Self>) {
        self.keys.shortcuts.reset_all();
        self.keys.recorder = None;
        self.save_shortcuts(cx);
    }

    /// Changes what the macOS Option key does.
    pub(crate) fn set_option_key(&mut self, option: OptionKey, cx: &mut Context<Self>) {
        self.keys.shortcuts.set_option_key(option);
        self.save_shortcuts(cx);
    }

    /// Reports the bindings to the host; a failure shows on the page and the
    /// change still applies for this run (SC-20).
    fn save_shortcuts(&mut self, cx: &mut Context<Self>) {
        let stored = self
            .keys
            .store
            .as_ref()
            .is_none_or(|store| store(&self.keys.shortcuts));
        self.keys.not_saved = !stored;
        cx.notify();
    }

    /// Ends editing when focus left the row or the page is gone.
    pub(super) fn advance_recorder(&mut self, window: &Window) {
        if self.keys.recorder.is_none() {
            return;
        }
        let on_page = self.settings_mode == Some(SettingsScope::Deck)
            && self.settings_section == SettingsSection::Keyboard;
        let focus_left = self.keys.focus.is_none()
            && !self.inputs.focused_scope(window).is_some_and(|scope| {
                [RECORDER_SCOPE, CANCEL_SCOPE, USE_SCOPE].contains(&scope.as_str())
            });
        if !on_page || focus_left {
            self.keys.recorder = None;
        }
    }

    /// Focuses what the last edit asked for, now that it is rendered.
    pub(super) fn apply_recorder_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(scope) = self.keys.focus.take() {
            self.focus_scope(&scope, window, cx);
        }
    }
}
