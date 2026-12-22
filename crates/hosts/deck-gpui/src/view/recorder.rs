//! Device-local shortcut editing: the live bindings and the recorder of the
//! Keyboard page (`11-shortcuts.md` › Editing).

use std::rc::Rc;

use gpui::{Context, Keystroke, Subscription, Window};

use super::DeckView;
use super::terminal_input::chord_of;
use crate::render::keyboard_settings::OPTION_CHANGE_SCOPE;
use crate::render::settings::{SettingsScope, SettingsSection};
use crate::shortcuts::{Action, Chord, Key, OptionKey, Platform, Refusal, Shortcuts, Verdict};

/// Focus scope of the chord chip while a row is being edited.
pub(crate) const RECORDER_SCOPE: &str = "chrome:shortcut-recorder";
/// Focus scope of the recorder's `Cancel`.
pub(crate) const CANCEL_SCOPE: &str = "chrome:shortcut-cancel";
/// Focus scope of the warning's `Use anyway`.
pub(crate) const USE_SCOPE: &str = "chrome:shortcut-use";

/// Every button and chip of the page has a scope that starts with this.
const PAGE_BUTTON_PREFIX: &str = "chrome:shortcut-";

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

/// `select_worker` keeps the modifiers of the digit the user pressed (SC-4).
fn recorded_form(action: Action, chord: Chord) -> Chord {
    match chord.key {
        Key::Char('1'..='9') if action == Action::SelectWorker => Chord {
            key: Key::Digits,
            ..chord
        },
        _ => chord,
    }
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
    /// The window-focus watch, made at the first frame.
    activation: Option<Subscription>,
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
        // While `Press keys` shows, every key is recorded, wherever focus is
        // (SC-6). Under a warning or a refusal line, some keys pass on.
        if recorder.phase != Phase::Recording
            && let Some(taken) = self.drive_row_line(recorder.phase, keystroke, window, cx)
        {
            return taken;
        }
        if !matches!(recorder.phase, Phase::Warning(_))
            && let Some(chord) = chord_of(keystroke, self.held_keys(cx))
        {
            let chord = recorded_form(recorder.action, chord);
            self.judge_chord(recorder.action, chord, cx);
        }
        true
    }

    /// Handles a key that drives the buttons under a warning or refusal
    /// line, and says whether it was taken. `None` leaves it to be recorded.
    fn drive_row_line(
        &mut self,
        phase: Phase,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        // A key pressed with focus gone from the row ends the edit.
        if !self.on_recorder(window) {
            self.keys.recorder = None;
            cx.notify();
            return Some(false);
        }
        let modifiers = &keystroke.modifiers;
        let key = keystroke.key.as_str();
        if key == "tab" && !(modifiers.control || modifiers.alt || modifiers.platform) {
            self.tab_recorder(phase, modifiers.shift, window, cx);
            return Some(true);
        }
        let on_button = self
            .inputs
            .focused_scope(window)
            .is_some_and(|scope| scope == CANCEL_SCOPE || scope == USE_SCOPE);
        let presses = !modifiers.modified() && (key == "enter" || key == "space");
        (presses && on_button).then_some(false)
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
        self.save_shortcuts(cx);
        // `Reset all` is gone now; the first row's button always exists.
        self.leave_row(Action::ALL[0], cx);
    }

    /// Changes what the macOS Option key does.
    pub(crate) fn set_option_key(&mut self, option: OptionKey, cx: &mut Context<Self>) {
        self.keys.shortcuts.set_option_key(option);
        self.save_shortcuts(cx);
        self.keys.recorder = None;
        self.keys.focus = Some(OPTION_CHANGE_SCOPE.to_owned());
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

    /// Whether focus is on the edited row, or about to be.
    fn on_recorder(&self, window: &Window) -> bool {
        self.keys.focus.is_some()
            || self.inputs.focused_scope(window).is_some_and(|scope| {
                [RECORDER_SCOPE, CANCEL_SCOPE, USE_SCOPE].contains(&scope.as_str())
            })
    }

    /// Ends editing when focus left the page's buttons or the page is gone.
    ///
    /// Focus on another button of the page waits for the release, so the
    /// row does not move under the pointer before the click lands.
    pub(super) fn advance_recorder(&mut self, window: &Window) {
        if self.keys.recorder.is_none() {
            return;
        }
        let on_page = self.settings_mode == Some(SettingsScope::Deck)
            && self.settings_section == SettingsSection::Keyboard;
        let on_button = self
            .inputs
            .focused_scope(window)
            .is_some_and(|scope| scope.starts_with(PAGE_BUTTON_PREFIX));
        if !on_page || !(on_button || self.keys.focus.is_some()) {
            self.keys.recorder = None;
        }
    }

    /// Ends editing after a press that moved focus but clicked nothing.
    pub(crate) fn end_abandoned_recording(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.keys.recorder.is_some() && !self.on_recorder(window) {
            self.keys.recorder = None;
            cx.notify();
        }
    }

    /// Ends a recording when the OS window loses focus.
    pub(super) fn watch_window_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys.activation.is_some() {
            return;
        }
        let watch = cx.observe_window_activation(window, |view, window, cx| {
            let recording = view
                .keys
                .recorder
                .is_some_and(|recorder| recorder.phase == Phase::Recording);
            if recording && !window.is_window_active() {
                view.keys.recorder = None;
                cx.notify();
            }
        });
        self.keys.activation = Some(watch);
    }

    /// Focuses what the last edit asked for, now that it is rendered.
    pub(super) fn apply_recorder_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(scope) = self.keys.focus.take() {
            self.focus_scope(&scope, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::terminal_input::HeldKeys;

    #[test]
    fn a_shifted_digit_symbol_records_the_worker_slots_sc_4() {
        let held = HeldKeys {
            shift: true,
            us_symbols: true,
        };
        let keystroke = Keystroke::parse("ctrl-@").expect("keystroke");
        let chord = chord_of(&keystroke, held).expect("chord");
        let got = recorded_form(Action::SelectWorker, chord);
        assert_eq!(got, Chord::parse("ctrl+shift+1-9").expect("chord"));
        assert_eq!(recorded_form(Action::NewTab, chord), chord);
    }
}
