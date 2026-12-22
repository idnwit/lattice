//! Device-local create-project dialog state: focus transitions, keyboard
//! paths, draft submission, and modal Tab containment.
//!
//! GPUI 0.3 has no built-in Tab keybinding or focus trap, so this view drives
//! `Window::focus_next`/`focus_prev` for the shell and its own scope cycle for
//! the modal. Fields use the same interim draft editor as the add-worker
//! paste field: typed characters and backspace edit the draft, and the
//! platform paste chord appends clipboard text, and input-method commits
//! arrive through the input handler (`13-input-methods.md`).

use gpui::{Context, KeyDownEvent, Window};
use lattice_deck_model::{ChromeInput, ProjectCreateFields, ProjectCreateFrame, ShellInput};

use super::DeckView;
use super::add_worker::{is_paste_chord, is_tab};
use crate::render::project_create::{
    CLOSE_SCOPE, FOLDER_SCOPE, NAME_SCOPE, OVERLAY_SCOPE, SUBMIT_SCOPE,
};
use crate::render::projects::PROJECT_OPEN_SCOPE;
use crate::view::draft::{DraftEdit, edit_draft};

/// Coarse create-project surface state for focus transitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ProjectCreateView {
    /// No create-project dialog is shown.
    Closed,
    /// The create-project dialog is shown, with its in-flight flag.
    Dialog { pending: bool },
}

impl ProjectCreateView {
    /// Projects `frame` to its focus-relevant state.
    pub(super) fn of(frame: &ProjectCreateFrame) -> Self {
        match frame {
            ProjectCreateFrame::Closed => Self::Closed,
            ProjectCreateFrame::Dialog(dialog) => Self::Dialog {
                pending: dialog.pending(),
            },
        }
    }
}

impl DeckView {
    /// Applies create-project focus changes only when the surface state
    /// changes, never on every render.
    pub(super) fn advance_project_create_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = ProjectCreateView::of(self.frame.project_create());
        if next == self.project_create_surface {
            return;
        }
        let previous = self.project_create_surface;
        self.project_create_surface = next;
        self.transition_project_create_focus(previous, next, window, cx);
    }

    fn transition_project_create_focus(
        &mut self,
        previous: ProjectCreateView,
        next: ProjectCreateView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (previous, next) {
            (ProjectCreateView::Closed, ProjectCreateView::Dialog { .. }) => {
                self.capture_project_return_focus(window);
                self.focus_scope(NAME_SCOPE, window, cx);
            }
            (
                ProjectCreateView::Dialog { pending: false },
                ProjectCreateView::Dialog { pending: true },
            ) => {
                if self.inputs.focused_scope(window).as_deref() == Some(SUBMIT_SCOPE) {
                    self.focus_scope(NAME_SCOPE, window, cx);
                }
            }
            (_, ProjectCreateView::Closed) => self.project_create_restore_focus = true,
            _ => {}
        }
    }

    fn capture_project_return_focus(&mut self, window: &Window) {
        self.project_create_return_focus = self
            .inputs
            .focused_scope(window)
            .filter(|scope| !is_project_modal_scope(scope));
    }

    /// Restores focus after the closing frame was rendered, so a control that
    /// disappeared in that frame (the PS-7 empty-state action after a
    /// successful create) is not focused and dropped by `retain_seen`.
    pub(super) fn apply_project_create_focus_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.project_create_restore_focus) {
            return;
        }
        let stored = self.project_create_return_focus.take();
        let target = stored
            .as_deref()
            .and_then(|scope| self.inputs.focus.get(scope).cloned())
            .or_else(|| self.inputs.focus.get(PROJECT_OPEN_SCOPE).cloned());
        if let Some(handle) = target {
            handle.focus(window, cx);
            return;
        }
        window.blur(cx);
    }

    /// Submits the two dialog fields to the host; the Create button and Enter
    /// in either field use it.
    ///
    /// TBD: how over-bound fields are presented is open (PS-12); an
    /// over-bound draft keeps the dialog open, shows the interim local
    /// bounds failure, and emits nothing.
    pub(crate) fn submit_project_create(&mut self, cx: &mut Context<Self>) {
        if self.project_create_pending() {
            return;
        }
        let name = self.inputs.draft(NAME_SCOPE).unwrap_or_default();
        let folder = self.inputs.draft(FOLDER_SCOPE).unwrap_or_default();
        let Ok(fields) = ProjectCreateFields::try_new(name, folder) else {
            return;
        };
        let submit = ShellInput::Chrome(ChromeInput::SubmitProjectCreate(fields));
        let _delivery = self.emit(submit, cx);
    }

    fn project_create_pending(&self) -> bool {
        matches!(
            self.frame.project_create(),
            ProjectCreateFrame::Dialog(dialog) if dialog.pending()
        )
    }

    /// Edits the draft of one create-project field: Enter submits, Escape
    /// closes, and the paste chord appends clipboard text.
    pub(crate) fn key_down_project_create_field(
        &mut self,
        scope: &str,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_project_create(cx);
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
        if event.keystroke.key == "enter" && event.keystroke.modifiers.alt {
            return;
        }
        let bound =
            self.is_bound(&event.keystroke, cx) || self.defer_text_key(&event.keystroke, cx);
        let edit = {
            let draft = self.inputs.drafts.entry(scope.to_owned()).or_default();
            edit_draft(draft, &event.keystroke, bound)
        };
        match edit {
            DraftEdit::Submit => {
                self.submit_project_create(cx);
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
    pub(crate) fn key_down_project_create_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_project_create(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_project_create(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    /// Known dialogs close through one device-local command.
    pub(super) fn close_project_create(&mut self, cx: &mut Context<Self>) {
        let close = ShellInput::Chrome(ChromeInput::CloseProjectCreate);
        let _delivery = self.emit(close, cx);
    }

    pub(super) fn tab_project_create(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = self.project_create_tab_scopes();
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

    fn project_create_tab_scopes(&self) -> Vec<&'static str> {
        match self.frame.project_create() {
            ProjectCreateFrame::Closed => Vec::new(),
            ProjectCreateFrame::Dialog(dialog) => {
                let mut scopes = vec![NAME_SCOPE, FOLDER_SCOPE];
                if !dialog.pending() && self.project_create_drafts_in_bounds() {
                    scopes.push(SUBMIT_SCOPE);
                }
                scopes.push(CLOSE_SCOPE);
                scopes
            }
        }
    }

    /// Whether the device-local drafts fit the request bounds, matching the
    /// rendered Create button's enabled rule.
    fn project_create_drafts_in_bounds(&self) -> bool {
        let name = self.inputs.draft(NAME_SCOPE).unwrap_or_default();
        let folder = self.inputs.draft(FOLDER_SCOPE).unwrap_or_default();
        ProjectCreateFields::try_new(name, folder).is_ok()
    }
}

/// Whether `scope` belongs to the create-project modal surface.
fn is_project_modal_scope(scope: &str) -> bool {
    matches!(
        scope,
        NAME_SCOPE | FOLDER_SCOPE | OVERLAY_SCOPE | SUBMIT_SCOPE | CLOSE_SCOPE
    )
}
