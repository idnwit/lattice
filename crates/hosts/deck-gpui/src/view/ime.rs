//! Platform text input on the deck view (`13-input-methods.md`): which target
//! takes it, what is composing, and what a commit sends.

use std::ops::Range;

#[cfg(test)]
use gpui::Entity;
use gpui::{Bounds, Context, Pixels, Window};
use lattice_input_events::InputEvent;

use super::composition::{Composition, commit_keys, draft_text, is_dead_accent};
#[cfg(test)]
use super::ime_handler::DeckInput;
use super::stale::Stale;
use super::terminal_state::TerminalInputTarget;
use super::{DeckView, Inputs};

/// Where platform text goes (IME-1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextTarget {
    /// A terminal, which takes keys.
    Terminal(TerminalInputTarget),
    /// A text field, which takes draft text; the value is its scope.
    Draft(String),
}

impl TextTarget {
    /// Device-local focus scope of the target.
    pub(crate) fn scope(&self) -> &str {
        match self {
            Self::Terminal(target) => &target.scope,
            Self::Draft(scope) => scope,
        }
    }
}

/// How sent text treats focus.
#[derive(Clone, Copy)]
enum Sending {
    /// The target has focus; `shift` is the one of the key behind the text.
    Focused { shift: bool },
    /// Focus may be elsewhere and is not moved.
    InPlace,
}

/// A printable key left to the platform text system (IME-21).
pub(super) struct DeferredKey {
    pub(super) text: String,
    pub(super) shift: bool,
}

/// Device-local input-method state.
#[derive(Default)]
pub(crate) struct ImeState {
    pub(super) composing: Option<(TextTarget, Composition)>,
    /// Kept so the commit of the same text keeps the key's `shift`.
    pub(super) deferred: Option<DeferredKey>,
    /// An accent a dead key gave up, until the key after it is known.
    pub(super) held: Option<(TextTarget, String)>,
    /// What the input method holds of a composition the deck dropped.
    pub(super) stale: Option<Stale>,
    /// Where the platform was last told the insertion point is.
    anchor: Option<Bounds<Pixels>>,
    #[cfg(test)]
    registered: Option<(TextTarget, Bounds<Pixels>)>,
    /// Stands in for the compositor of the test platform.
    #[cfg(test)]
    pub(crate) compositor: Option<&'static str>,
}

impl ImeState {
    /// The text composing in the target at `scope`.
    pub(crate) fn composing(&self, scope: &str) -> Option<&Composition> {
        self.composing
            .as_ref()
            .filter(|(target, _)| target.scope() == scope)
            .map(|(_, composition)| composition)
    }
}

impl DeckView {
    /// Takes a commit of the platform. A dead key that could not combine
    /// commits its accent just before the key, so that one waits (IME-20).
    pub(crate) fn ime_platform_commit(
        &mut self,
        target: &TextTarget,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        self.send_held_accent(cx);
        self.drop_composition_elsewhere(target);
        let gives_up_accent = self
            .ime
            .composing(target.scope())
            .is_some_and(|composed| composed.text() == text && is_dead_accent(text));
        if !gives_up_accent {
            let text = match self.ime.stale.take() {
                Some(stale) => stale.commit(text),
                None => text.to_owned(),
            };
            self.ime_commit(target, &text, cx);
            return;
        }
        self.ime.composing = None;
        self.ime.held = Some((target.clone(), text.to_owned()));
        // Runs once the platform is done with this event, key included.
        cx.spawn(async move |view, cx| {
            // The view is gone only when the window closed.
            view.update(cx, |view, cx| view.send_held_accent(cx)).ok();
        })
        .detach();
        cx.notify();
    }

    /// Sends the accent still waiting for its key, if any. Focus may have
    /// moved on meanwhile, so it stays where it is (IME-20).
    pub(super) fn send_held_accent(&mut self, cx: &mut Context<Self>) {
        if let Some((target, text)) = self.ime.held.take() {
            self.send_text(&target, &text, Sending::InPlace, cx);
        }
    }

    /// Sends committed text once, whole, to `target` and ends composing
    /// (IME-3 to IME-7).
    pub(crate) fn ime_commit(&mut self, target: &TextTarget, text: &str, cx: &mut Context<Self>) {
        let ended = self.ime.composing.take().is_some();
        let shift = self
            .ime
            .deferred
            .take()
            .is_some_and(|key| key.shift && key.text == text);
        self.send_text(target, text, Sending::Focused { shift }, cx);
        if ended {
            cx.notify();
        }
    }

    /// The keys or draft text of one commit.
    fn send_text(
        &mut self,
        target: &TextTarget,
        text: &str,
        send: Sending,
        cx: &mut Context<Self>,
    ) {
        match target {
            TextTarget::Terminal(terminal) => {
                for name in commit_keys(text) {
                    let key = InputEvent::Key {
                        name,
                        shift: matches!(send, Sending::Focused { shift: true }),
                        ctrl: false,
                        alt: false,
                        meta: false,
                    };
                    if matches!(send, Sending::InPlace) {
                        let _delivery = self.emit(terminal.viewer(key), cx);
                    } else {
                        self.deliver_terminal(terminal, key, cx);
                    }
                }
            }
            TextTarget::Draft(scope) => {
                let text = draft_text(text);
                if !text.is_empty() {
                    self.inputs.append_draft(scope, &text);
                    cx.notify();
                }
            }
        }
    }

    /// Takes a composing update; nothing is sent (IME-10, IME-12).
    pub(crate) fn ime_preedit(
        &mut self,
        target: &TextTarget,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if !text.is_empty() {
            self.send_held_accent(cx);
        }
        self.ime.deferred = None;
        self.drop_composition_elsewhere(target);
        // Only an update of the whole composition can be told from the old one.
        let text = match self.ime.stale.take() {
            Some(stale) if range.is_none() => {
                let (kept, typed) = stale.update(text);
                self.ime.stale = kept;
                typed
            }
            _ => text.to_owned(),
        };
        let previous = self.ime.composing(target.scope());
        self.ime.composing = Composition::update(previous, range, &text, selected)
            .map(|composition| (target.clone(), composition));
        cx.notify();
    }

    /// The platform accepted the composing text, as on a pointer press: it is
    /// sent once, if its target still holds focus (IME-17).
    pub(crate) fn ime_accept(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some((target, composition)) = self.composing_focused(window) {
            self.ime_commit(&target, composition.text(), cx);
        }
        // The platform reset the input method, which now holds nothing.
        self.ime.stale = None;
    }

    /// Drops a composition whose target lost focus or is gone (IME-18).
    pub(crate) fn drop_unfocused_composition(&mut self, window: &Window) {
        if self.composing_focused(window).is_none() {
            self.drop_composition();
        }
    }

    fn drop_composition_elsewhere(&mut self, target: &TextTarget) {
        if self.ime.composing(target.scope()).is_none() {
            self.drop_composition();
        }
    }

    /// Ends composing on the deck's side only: the input method still holds
    /// the text, so its later updates are filtered (IME-25).
    pub(super) fn drop_composition(&mut self) {
        let Some((_, composition)) = self.ime.composing.take() else {
            return;
        };
        if !is_dead_accent(composition.text()) {
            let held = self.ime.stale.take();
            self.ime.stale = Some(Stale::dropped(held, composition.text()));
        }
    }

    pub(super) fn composing_focused(&self, window: &Window) -> Option<(TextTarget, Composition)> {
        self.ime
            .composing
            .as_ref()
            .filter(|(target, _)| self.inputs.is_focused(target.scope(), window))
            .cloned()
    }

    /// Records the insertion point of the focused target, and tells the
    /// platform when it moved (IME-11).
    pub(crate) fn text_target_painted(
        &mut self,
        _target: &TextTarget,
        anchor: Bounds<Pixels>,
        window: &mut Window,
    ) {
        #[cfg(test)]
        {
            self.ime.registered = Some((_target.clone(), anchor));
        }
        if self.ime.anchor.replace(anchor) != Some(anchor) {
            window.invalidate_character_coordinates();
        }
    }

    /// The handler the last painted frame registered.
    #[cfg(test)]
    pub(crate) fn registered_input(&self, view: Entity<Self>) -> Option<DeckInput> {
        let (target, anchor) = self.ime.registered.clone()?;
        Some(DeckInput::new(view, target, anchor))
    }

    /// Draft text of one field, for tests.
    #[cfg(test)]
    pub(crate) fn draft(&self, scope: &str) -> Option<String> {
        self.inputs.draft(scope)
    }
}

impl Inputs {
    fn append_draft(&mut self, scope: &str, text: &str) {
        self.drafts
            .entry(scope.to_owned())
            .or_default()
            .push_str(text);
    }

    fn is_focused(&self, scope: &str, window: &Window) -> bool {
        self.focus
            .get(scope)
            .is_some_and(|handle| handle.is_focused(window))
    }
}
