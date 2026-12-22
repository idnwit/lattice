//! Keys that reach the deck while platform text input is involved
//! (`13-input-methods.md` IME-13 to IME-15, IME-21).

use gpui::{App, Context, KeyDownEvent, Keystroke, Modifiers, PlatformInput, Window};

use super::DeckView;
use super::composition::{composed_base, is_dead_accent, text_key};
use super::ime::DeferredKey;

impl DeckView {
    /// Sees every key press first. Takes one that reaches the deck while
    /// composing, so that it runs no chord and is not sent as a key; returns
    /// `false` when the key is the deck's to handle.
    pub(crate) fn take_composing_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.settle_held_accent(keystroke, cx);
        let Some((target, composition)) = self.composing_focused(window) else {
            // A key the input method did not keep shows that it holds nothing.
            // On macOS the key reaches the deck before the input method.
            if text_key(keystroke).is_some() && !cx.platform_info().is_mac() {
                self.ime.stale = None;
            }
            return false;
        };
        if let Some(text) = text_key(keystroke) {
            if is_dead_accent(composition.text()) || self.commits_arrive_as_keys(cx) {
                self.defer(text, keystroke.modifiers.shift);
                self.ime_commit(&target, text, cx);
                return true;
            }
            // The input method passed its own key on: what it composed goes
            // first, so that neither is lost.
            self.drop_composition();
            self.ime_commit(&target, composition.text(), cx);
            return false;
        }
        if keystroke.key == "escape" {
            self.drop_composition();
            cx.notify();
        } else if is_dead_accent(composition.text()) {
            return self.take_dead_key_press(keystroke, window, cx);
        }
        true
    }

    /// A key without text while a dead key composes: the dead key itself, or
    /// a chord, which ends the composition and acts (IME-23).
    fn take_dead_key_press(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if !(modifiers.control || modifiers.alt || modifiers.platform) {
            return true;
        }
        self.ime.composing = None;
        cx.notify();
        // Text on a chord can be what xkb composed, and `key` then names that.
        let Some(composed) = &keystroke.key_char else {
            return false;
        };
        match composed_base(&keystroke.key, composed) {
            Some(base) if base == keystroke.key => false,
            Some(base) => {
                press_as(modifiers, base, window, cx);
                true
            }
            // Which key was pressed is unknown, and no chord is guessed.
            None => true,
        }
    }

    /// The key after a given-up accent decides it: `escape`, `backspace`,
    /// `enter`, and chords drop it, any other key follows it (IME-20).
    fn settle_held_accent(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let modifiers = &keystroke.modifiers;
        let drops = matches!(keystroke.key.as_str(), "escape" | "backspace" | "enter")
            || modifiers.control
            || modifiers.alt
            || modifiers.platform;
        if drops {
            self.ime.held = None;
        } else {
            self.send_held_accent(cx);
        }
    }

    /// Wayland delivers a one-byte commit as a key press (IME-14).
    fn commits_arrive_as_keys(&self, cx: &App) -> bool {
        #[cfg(test)]
        if let Some(compositor) = self.ime.compositor {
            return compositor == "Wayland";
        }
        cx.compositor_name() == "Wayland"
    }

    /// Whether `keystroke` is left to the platform text system: on macOS that
    /// is how an input source composes a printable key (IME-21), and
    /// everywhere it keeps a key that types several scalars whole (IME-3).
    pub(crate) fn defer_text_key(&mut self, keystroke: &Keystroke, cx: &App) -> bool {
        let Some(text) = text_key(keystroke) else {
            return false;
        };
        let whole_or_composed = cx.platform_info().is_mac() || text.chars().nth(1).is_some();
        if !whole_or_composed || self.is_bound(keystroke, cx) {
            return false;
        }
        self.defer(text, keystroke.modifiers.shift);
        true
    }

    fn defer(&mut self, text: &str, shift: bool) {
        self.ime.deferred = Some(DeferredKey {
            text: text.to_owned(),
            shift,
        });
    }
}

/// Presses the chord of `key`, before any later platform event.
fn press_as(modifiers: Modifiers, key: String, window: &Window, cx: &mut App) {
    let press = PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke {
            modifiers,
            key,
            key_char: None,
        },
        is_held: false,
        prefer_character_input: false,
    });
    window.defer(cx, move |window, cx| {
        window.dispatch_event(press, cx);
    });
}
