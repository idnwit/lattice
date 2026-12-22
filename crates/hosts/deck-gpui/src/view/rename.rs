//! Device-local rename prompt state: focus transitions, keyboard paths,
//! prefilled draft editing, submission, and modal Tab containment.

use gpui::{Context, KeyDownEvent, Window};
use lattice_deck_model::{ChromeInput, RenameFrame, RenameTarget, ShellInput, WorkerId};

use super::DeckView;
use super::add_worker::{is_paste_chord, is_tab};
use crate::render::rename::{
    BACKDROP_SCOPE, CANCEL_SCOPE, CLOSE_SCOPE, FIELD_SCOPE, OVERLAY_SCOPE, SUBMIT_SCOPE,
};
use crate::view::draft::{DraftEdit, edit_draft};

/// Coarse rename-prompt surface state for focus and draft transitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum RenameView {
    /// No rename prompt is shown.
    Closed,
    /// The rename prompt is open for `(worker, target)`.
    Open {
        worker: WorkerId,
        target: RenameTarget,
        pending: bool,
    },
}

impl RenameView {
    /// Projects `frame` to its focus-relevant state.
    pub(super) fn of(frame: &RenameFrame) -> Self {
        match frame {
            RenameFrame::Closed => Self::Closed,
            RenameFrame::Dialog(dialog) => Self::Open {
                worker: dialog.worker().clone(),
                target: dialog.target().clone(),
                pending: dialog.pending(),
            },
        }
    }
}

impl DeckView {
    /// Applies rename-prompt focus and draft initialization only on state
    /// transitions, never on every render.
    pub(super) fn advance_rename_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = RenameView::of(self.frame.rename());
        if next == self.rename_surface {
            return;
        }
        let previous = std::mem::replace(&mut self.rename_surface, next.clone());
        self.transition_rename_focus(previous, next, window, cx);
    }

    fn transition_rename_focus(
        &mut self,
        previous: RenameView,
        next: RenameView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (&previous, &next) {
            (RenameView::Closed, RenameView::Open { .. }) => {
                self.rename_return_focus = self.capture_modal_return_focus(window, is_rename_scope);
                self.init_rename_draft();
                self.focus_scope(FIELD_SCOPE, window, cx);
            }
            (
                RenameView::Open {
                    worker: prev_w,
                    target: prev_t,
                    ..
                },
                RenameView::Open {
                    worker: next_w,
                    target: next_t,
                    ..
                },
            ) if (prev_w, prev_t) != (next_w, next_t) => {
                self.init_rename_draft();
                self.focus_scope(FIELD_SCOPE, window, cx);
            }
            (RenameView::Open { pending: false, .. }, RenameView::Open { pending: true, .. }) => {
                if self.inputs.focused_scope(window).as_deref() == Some(SUBMIT_SCOPE) {
                    self.focus_scope(FIELD_SCOPE, window, cx);
                }
            }
            (RenameView::Open { .. }, RenameView::Closed) => {
                self.rename_restore_focus = true;
            }
            _ => {}
        }
    }

    fn init_rename_draft(&mut self) {
        if let RenameFrame::Dialog(dialog) = self.frame.rename() {
            self.inputs
                .drafts
                .insert(FIELD_SCOPE.to_owned(), dialog.initial_name().to_owned());
        }
    }

    /// Restores focus after the closing frame rendered.
    pub(super) fn apply_rename_focus_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.rename_restore_focus) {
            return;
        }
        let stored = self.rename_return_focus.take();
        self.restore_modal_focus(stored, window, cx);
    }

    /// Submits the edited display name or title to the host.
    pub(crate) fn submit_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename_pending() {
            return;
        }
        let name = self.inputs.draft(FIELD_SCOPE).unwrap_or_default();
        let _delivery = self.emit(ShellInput::Chrome(ChromeInput::SubmitRename { name }), cx);
    }

    /// Closes the device-local rename prompt without sending an RPC (PSA-7).
    pub(crate) fn close_rename(&mut self, cx: &mut Context<Self>) {
        let _delivery = self.emit(ShellInput::Chrome(ChromeInput::CloseRename), cx);
    }

    fn rename_pending(&self) -> bool {
        matches!(self.frame.rename(), RenameFrame::Dialog(dialog) if dialog.pending())
    }

    /// Edits the single-line rename draft: Enter submits, Escape closes.
    pub(crate) fn key_down_rename_field(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.close_rename(cx);
            cx.stop_propagation();
            return;
        }
        if self.rename_pending() {
            return;
        }
        if is_paste_chord(&event.keystroke) {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let draft = self
                    .inputs
                    .drafts
                    .entry(FIELD_SCOPE.to_owned())
                    .or_default();
                draft.push_str(&text);
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key == "enter" && event.keystroke.modifiers.alt {
            return;
        }
        let bound =
            self.is_bound(&event.keystroke, cx) || self.defer_text_key(&event.keystroke, cx);
        let edit = {
            let draft = self
                .inputs
                .drafts
                .entry(FIELD_SCOPE.to_owned())
                .or_default();
            edit_draft(draft, &event.keystroke, bound)
        };
        match edit {
            DraftEdit::Submit => {
                self.submit_rename(cx);
                cx.stop_propagation();
            }
            DraftEdit::Changed => {
                cx.notify();
                cx.stop_propagation();
            }
            DraftEdit::Ignored => {}
        }
    }

    /// Overlay key path: Escape closes, Tab cycles rename modal controls only.
    pub(crate) fn key_down_rename_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_rename(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_rename(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn tab_rename(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = self.rename_tab_scopes();
        self.cycle_focus_scopes(&scopes, backward, window, cx);
    }

    fn rename_tab_scopes(&self) -> Vec<&'static str> {
        match self.frame.rename() {
            RenameFrame::Closed => Vec::new(),
            RenameFrame::Dialog(dialog) => {
                let mut scopes = vec![FIELD_SCOPE, CANCEL_SCOPE];
                if !dialog.pending() {
                    scopes.push(SUBMIT_SCOPE);
                }
                scopes.push(CLOSE_SCOPE);
                scopes
            }
        }
    }
}

fn is_rename_scope(scope: &str) -> bool {
    matches!(
        scope,
        OVERLAY_SCOPE | BACKDROP_SCOPE | FIELD_SCOPE | SUBMIT_SCOPE | CANCEL_SCOPE | CLOSE_SCOPE
    )
}
