//! Device-local app-picker dialog state: focus transitions, keyboard paths,
//! and modal Tab containment.

use gpui::{Context, KeyDownEvent, Window};
use lattice_deck_model::{AppPickerFrame, ChromeInput, ShellInput};

use super::DeckView;
use super::add_worker::is_tab;
use crate::render::TAB_ADD_SCOPE;
use crate::render::app_picker::{CLOSE_SCOPE, ENTRY_PREFIX, OVERLAY_SCOPE, entry_scope};

/// Coarse app-picker surface state for focus transitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AppPickerView {
    /// No picker dialog is shown.
    Closed,
    /// The picker dialog is shown with its pending flag and entry apps.
    Open {
        /// Whether the dialog's worker has a creation in flight.
        pending: bool,
        /// Host-supplied entry application ids in list order.
        entries: Vec<String>,
    },
}

impl AppPickerView {
    /// Projects `frame` to its focus-relevant state.
    pub(super) fn of(frame: &AppPickerFrame) -> Self {
        match frame {
            AppPickerFrame::Closed => Self::Closed,
            AppPickerFrame::Open(dialog) => Self::Open {
                pending: dialog.pending(),
                entries: dialog
                    .entries()
                    .iter()
                    .map(|entry| entry.app().to_owned())
                    .collect(),
            },
        }
    }
}

impl DeckView {
    /// Applies app-picker focus changes only when the surface state changes.
    pub(super) fn advance_app_picker_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = AppPickerView::of(self.frame.app_picker());
        if next == self.app_picker_surface {
            return;
        }
        let previous = self.app_picker_surface.clone();
        self.app_picker_surface = next.clone();
        self.transition_app_picker_focus(previous, next, window, cx);
    }

    fn transition_app_picker_focus(
        &mut self,
        previous: AppPickerView,
        next: AppPickerView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (previous, next.clone()) {
            (AppPickerView::Closed, AppPickerView::Open { pending, entries }) => {
                self.capture_app_picker_return_focus(window);
                let target = if pending {
                    CLOSE_SCOPE.to_owned()
                } else {
                    entries
                        .first()
                        .map(|app| entry_scope(app))
                        .unwrap_or_else(|| CLOSE_SCOPE.to_owned())
                };
                self.focus_scope(&target, window, cx);
            }
            (
                AppPickerView::Open { pending: false, .. },
                AppPickerView::Open { pending: true, .. },
            ) => {
                let current = self.inputs.focused_scope(window);
                if current
                    .as_deref()
                    .is_some_and(|scope| scope.starts_with(ENTRY_PREFIX))
                {
                    self.focus_scope(CLOSE_SCOPE, window, cx);
                }
            }
            (AppPickerView::Open { .. }, AppPickerView::Closed) => {
                self.app_picker_restore_focus = true;
            }
            _ => {}
        }
    }

    fn capture_app_picker_return_focus(&mut self, window: &Window) {
        self.app_picker_return_focus = self
            .inputs
            .focused_scope(window)
            .filter(|scope| !is_app_picker_scope(scope));
    }

    /// Restores focus after the closing frame rendered, falling back to the
    /// tab-bar `+` when the replaced WS-9 action disappeared.
    pub(super) fn apply_app_picker_focus_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.app_picker_restore_focus) {
            return;
        }
        let stored = self.app_picker_return_focus.take();
        let target = stored
            .as_deref()
            .and_then(|scope| self.inputs.focus.get(scope).cloned())
            .or_else(|| self.inputs.focus.get(TAB_ADD_SCOPE).cloned());
        if let Some(handle) = target {
            handle.focus(window, cx);
            return;
        }
        window.blur(cx);
    }

    /// Overlay key path: Escape closes, Tab cycles modal controls only.
    pub(crate) fn key_down_app_picker_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_app_picker(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_app_picker(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn close_app_picker(&mut self, cx: &mut Context<Self>) {
        let close = ShellInput::Chrome(ChromeInput::CloseAppPicker);
        let _delivery = self.emit(close, cx);
    }

    pub(super) fn tab_app_picker(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = self.app_picker_tab_scopes();
        if scopes.is_empty() {
            return;
        }
        let current = self.inputs.focused_scope(window);
        let index = current
            .as_deref()
            .and_then(|scope| scopes.iter().position(|candidate| candidate == scope));
        let next = match (index, backward) {
            (Some(index), false) => (index + 1) % scopes.len(),
            (Some(index), true) => (index + scopes.len() - 1) % scopes.len(),
            (None, false) => 0,
            (None, true) => scopes.len() - 1,
        };
        if let Some(scope) = scopes.get(next) {
            self.focus_scope(scope, window, cx);
        }
    }

    fn app_picker_tab_scopes(&self) -> Vec<String> {
        match self.frame.app_picker() {
            AppPickerFrame::Closed => Vec::new(),
            AppPickerFrame::Open(dialog) => {
                let mut scopes = Vec::new();
                if !dialog.pending() {
                    scopes.extend(
                        dialog
                            .entries()
                            .iter()
                            .map(|entry| entry_scope(entry.app())),
                    );
                }
                scopes.push(CLOSE_SCOPE.to_owned());
                scopes
            }
        }
    }
}

/// Whether `scope` belongs to the app-picker modal surface.
fn is_app_picker_scope(scope: &str) -> bool {
    scope == OVERLAY_SCOPE || scope == CLOSE_SCOPE || scope.starts_with(ENTRY_PREFIX)
}
