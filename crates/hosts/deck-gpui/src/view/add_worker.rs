//! Device-local add-worker surface state: focus transitions, keyboard paths,
//! draft submission, and modal Tab containment.
//!
//! GPUI 0.3 has no built-in Tab keybinding or focus trap, so this view drives
//! `Window::focus_next`/`focus_prev` for the shell and its own scope cycle for
//! the modal. General chrome controls outside the add-worker surface are not
//! yet tab stops; that systemic limitation stays documented in the README.

use gpui::{Context, KeyDownEvent, Keystroke, Window};
use lattice_deck_model::{AddWorkerFrame, ChromeInput, ShellInput};

use super::DeckView;
use crate::render::add_worker::{
    CLOSE_SCOPE, COPY_SCOPE, DONE_SCOPE, OVERLAY_SCOPE, PASTE_SCOPE, SUBMIT_SCOPE,
};
use crate::render::chrome::ADD_WORKER_OPEN_SCOPE;
use crate::view::draft::{DraftEdit, edit_draft};

/// Coarse add-worker surface state for focus transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AddWorkerView {
    /// No add-worker surface is shown.
    Closed,
    /// The paste dialog is shown, with its in-flight submission flag.
    Dialog { pending: bool },
    /// The result surface is shown.
    Result,
}

impl AddWorkerView {
    /// Projects `frame` to its focus-relevant state.
    pub(super) fn of(frame: &AddWorkerFrame) -> Self {
        match frame {
            AddWorkerFrame::Closed => Self::Closed,
            AddWorkerFrame::Dialog(dialog) => Self::Dialog {
                pending: dialog.pending(),
            },
            AddWorkerFrame::Result(_) => Self::Result,
        }
    }
}

impl DeckView {
    /// Applies add-worker focus changes only when the surface state changes,
    /// never on every render.
    pub(super) fn advance_add_worker_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = AddWorkerView::of(self.frame.add_worker());
        if next == self.add_worker_surface {
            return;
        }
        let previous = self.add_worker_surface;
        self.add_worker_surface = next;
        self.transition_add_worker_focus(previous, next, window, cx);
    }

    /// Moves focus into a newly opened surface and back out on close.
    fn transition_add_worker_focus(
        &mut self,
        previous: AddWorkerView,
        next: AddWorkerView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (previous, next) {
            (AddWorkerView::Closed, AddWorkerView::Dialog { .. }) => {
                self.capture_return_focus(window);
                self.focus_scope(PASTE_SCOPE, window, cx);
            }
            (AddWorkerView::Closed, AddWorkerView::Result) => {
                self.capture_return_focus(window);
                self.focus_scope(COPY_SCOPE, window, cx);
            }
            (AddWorkerView::Dialog { pending: false }, AddWorkerView::Dialog { pending: true }) => {
                if self.inputs.focused_scope(window).as_deref() == Some(SUBMIT_SCOPE) {
                    self.focus_scope(PASTE_SCOPE, window, cx);
                }
            }
            (AddWorkerView::Dialog { .. }, AddWorkerView::Result) => {
                self.focus_scope(COPY_SCOPE, window, cx);
            }
            (AddWorkerView::Result, AddWorkerView::Dialog { .. }) => {
                self.focus_scope(PASTE_SCOPE, window, cx);
            }
            (_, AddWorkerView::Closed) => self.restore_return_focus(window, cx),
            _ => {}
        }
    }

    fn capture_return_focus(&mut self, window: &Window) {
        self.add_worker_return_focus = self
            .inputs
            .focused_scope(window)
            .filter(|scope| !is_modal_scope(scope));
    }

    fn restore_return_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stored = self.add_worker_return_focus.take();
        let target = stored
            .as_deref()
            .and_then(|scope| self.inputs.focus.get(scope).cloned())
            .or_else(|| self.inputs.focus.get(ADD_WORKER_OPEN_SCOPE).cloned());
        if let Some(handle) = target {
            handle.focus(window, cx);
            return;
        }
        window.blur(cx);
    }

    pub(super) fn focus_scope(&mut self, scope: &str, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.inputs.focus_handle(scope, cx);
        handle.focus(window, cx);
    }

    /// Submits the current add-worker paste draft to the host, exactly like
    /// an enter in the field; the `Add` button uses it.
    ///
    /// Routing acceptance is not validation success: host-reported errors keep
    /// the dialog open, so the draft stays until the rendered surface changes
    /// and `Inputs::retain_seen` drops it.
    pub(crate) fn submit_add_worker(&mut self, scope: &str, cx: &mut Context<Self>) {
        if self.add_worker_pending() {
            return;
        }
        let submit = ShellInput::Chrome(ChromeInput::SubmitAddWorkerPayload {
            payload: self.inputs.draft(scope).unwrap_or_default(),
        });
        let _delivery = self.emit(submit, cx);
    }

    fn add_worker_pending(&self) -> bool {
        matches!(
            self.frame.add_worker(),
            AddWorkerFrame::Dialog(dialog) if dialog.pending()
        )
    }

    /// Edits the draft of the add-worker paste field: enter submits the
    /// payload to the host, escape closes the surface (AW-5).
    ///
    /// The draft survives a refusal exactly like a viewer draft: validation
    /// belongs to the host, and a refused submission keeps the pasted text.
    pub(crate) fn key_down_add_worker(
        &mut self,
        scope: &str,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_add_worker(cx);
            cx.stop_propagation();
            return;
        }
        if is_paste_chord(&event.keystroke) {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                let draft = self.inputs.drafts.entry(scope.to_owned()).or_default();
                draft.push_str(&text);
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        // Add-worker-local rule: alt-enter neither submits nor inserts; generic
        // viewer inputs keep the unmodified draft editor (view/draft.rs).
        if event.keystroke.key == "enter" && event.keystroke.modifiers.alt {
            return;
        }
        let bound = self.is_bound(&event.keystroke, cx);
        let edit = {
            let draft = self.inputs.drafts.entry(scope.to_owned()).or_default();
            edit_draft(draft, &event.keystroke, bound)
        };
        match edit {
            DraftEdit::Submit => {
                self.submit_add_worker(scope, cx);
                cx.stop_propagation();
            }
            DraftEdit::Changed => {
                cx.notify();
                cx.stop_propagation();
            }
            DraftEdit::Ignored => {}
        }
    }

    /// Overlay key path: Escape closes, Tab cycles modal controls only.
    pub(crate) fn key_down_add_worker_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_add_worker(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_add_worker(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    /// Shell key path: Tab traversal, modal containment, and modal Escape
    /// when focus sits outside the overlay.
    pub(crate) fn key_down_shell(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A bound chord wins over focus keys; plain Tab, Shift+Tab, and Escape
        // cannot be bound.
        if !self.any_shell_modal_open() && self.dispatch_chrome_chord(&event.keystroke, cx) {
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.key_down_shell_tab(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        } else if event.keystroke.key == "escape" && self.key_down_shell_escape(cx) {
            cx.stop_propagation();
        }
    }

    fn any_shell_modal_open(&self) -> bool {
        self.kill_tab_confirm.is_some()
            || self.destructive_confirm_surface != super::DestructiveConfirmView::Closed
            || self.rename_surface != super::RenameView::Closed
            || self.app_picker_surface != super::AppPickerView::Closed
            || self.project_create_surface != super::ProjectCreateView::Closed
            || self.add_worker_surface != AddWorkerView::Closed
    }

    fn key_down_shell_tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.destructive_confirm_surface != super::DestructiveConfirmView::Closed {
            self.tab_destructive_confirm(backward, window, cx);
        } else if self.rename_surface != super::RenameView::Closed {
            self.tab_rename(backward, window, cx);
        } else if self.kill_tab_confirm.is_some() {
            self.tab_kill_confirm(backward, window, cx);
        } else if self.app_picker_surface != super::AppPickerView::Closed {
            self.tab_app_picker(backward, window, cx);
        } else if self.project_create_surface != super::ProjectCreateView::Closed {
            self.tab_project_create(backward, window, cx);
        } else if self.add_worker_surface != AddWorkerView::Closed {
            self.tab_add_worker(backward, window, cx);
        } else if backward {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    }

    fn key_down_shell_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.context_menu.is_some() {
            self.close_context_menu(cx);
        } else if self.destructive_confirm_surface != super::DestructiveConfirmView::Closed {
            self.close_destructive_confirm(cx);
        } else if self.rename_surface != super::RenameView::Closed {
            self.close_rename(cx);
        } else if self.kill_tab_confirm.is_some() {
            self.cancel_kill_tab_confirm(cx);
        } else if self.app_picker_surface != super::AppPickerView::Closed {
            self.close_app_picker(cx);
        } else if self.project_create_surface != super::ProjectCreateView::Closed {
            self.close_project_create(cx);
        } else if self.add_worker_surface != AddWorkerView::Closed {
            self.close_add_worker(cx);
        } else {
            return false;
        }
        true
    }

    fn close_add_worker(&mut self, cx: &mut Context<Self>) {
        let close = ShellInput::Chrome(ChromeInput::CloseAddWorker);
        let _delivery = self.emit(close, cx);
    }

    fn tab_add_worker(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let scopes = self.add_worker_tab_scopes();
        if scopes.is_empty() {
            return;
        }
        let current = self.inputs.focused_scope(window);
        let index = current
            .as_deref()
            .and_then(|scope| scopes.iter().position(|candidate| *candidate == scope));
        let next = match (index, backward) {
            (Some(index), false) => (index + 1) % scopes.len(),
            (Some(index), true) => (index + scopes.len() - 1) % scopes.len(),
            (None, false) => 0,
            (None, true) => scopes.len() - 1,
        };
        if let Some(scope) = scopes.get(next).copied() {
            self.focus_scope(scope, window, cx);
        }
    }

    fn add_worker_tab_scopes(&self) -> Vec<&'static str> {
        match self.frame.add_worker() {
            AddWorkerFrame::Closed => Vec::new(),
            AddWorkerFrame::Dialog(dialog) => {
                let mut scopes = vec![PASTE_SCOPE];
                if !dialog.pending() {
                    scopes.push(SUBMIT_SCOPE);
                }
                scopes.push(CLOSE_SCOPE);
                scopes
            }
            AddWorkerFrame::Result(_) => vec![COPY_SCOPE, DONE_SCOPE, CLOSE_SCOPE],
        }
    }
}

/// Whether `scope` belongs to the add-worker modal surface.
fn is_modal_scope(scope: &str) -> bool {
    matches!(
        scope,
        PASTE_SCOPE | OVERLAY_SCOPE | SUBMIT_SCOPE | CLOSE_SCOPE | COPY_SCOPE | DONE_SCOPE
    )
}

/// Whether `keystroke` is plain Tab or Shift-Tab.
pub(super) fn is_tab(keystroke: &Keystroke) -> bool {
    keystroke.key == "tab"
        && !keystroke.modifiers.control
        && !keystroke.modifiers.alt
        && !keystroke.modifiers.platform
        && !keystroke.modifiers.function
}

/// Whether `keystroke` is the platform paste chord. GPUI 0.3 delivers real
/// paste through `InputHandler`, which this interim field does not implement;
/// reading the clipboard on the chord keeps paste functional until that
/// handler lands.
pub(super) fn is_paste_chord(keystroke: &Keystroke) -> bool {
    keystroke.key == "v"
        && (keystroke.modifiers.control || keystroke.modifiers.platform)
        && !keystroke.modifiers.alt
        && !keystroke.modifiers.function
}
