//! GPUI `InputHandler` of one focused text target. The composing text is the
//! whole document the platform sees: sent text is out of its reach.

use std::ops::Range;

use gpui::{App, Bounds, Entity, InputHandler, Pixels, Point, UTF16Selection, Window};

use super::DeckView;
use super::ime::TextTarget;
use crate::shortcuts::OptionKey;

/// Platform text input for `target`, registered while it paints focused.
#[derive(Clone)]
pub(crate) struct DeckInput {
    view: Entity<DeckView>,
    target: TextTarget,
    /// Where the candidate window goes: the insertion point.
    anchor: Bounds<Pixels>,
}

impl DeckInput {
    pub(crate) fn new(view: Entity<DeckView>, target: TextTarget, anchor: Bounds<Pixels>) -> Self {
        Self {
            view,
            target,
            anchor,
        }
    }
}

impl InputHandler for DeckInput {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        let composing = self.view.read(cx).ime.composing(self.target.scope());
        Some(UTF16Selection {
            range: composing.map_or(0..0, |text| text.selected()),
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let composing = self.view.read(cx).ime.composing(self.target.scope());
        composing.map(|text| 0..text.len_utf16())
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        let composing = self.view.read(cx).ime.composing(self.target.scope());
        composing.map(|text| text.slice(range))
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut App,
    ) {
        // A commit ends the composition whatever range it names; replacing
        // the composition with nothing cancels it.
        self.view.update(cx, |view, cx| {
            view.ime_platform_commit(&self.target, text, cx)
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.ime_preedit(&self.target, range, text, selected, cx)
        });
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| view.ime_accept(window, cx));
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        Some(self.anchor)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }

    /// A held letter repeats; it opens no accent popup (IME-22).
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }

    /// Not while Option is held as Alt: the input source would take the chord
    /// (SC-18).
    fn prefers_ime_for_printable_keys(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let option = self.view.read(cx).shortcuts().option_key();
        !(window.modifiers().alt && option == OptionKey::Alt)
    }

    fn element_bounds(&mut self, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.anchor)
    }
}
