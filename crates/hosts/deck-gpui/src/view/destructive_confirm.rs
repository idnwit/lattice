//! Device-local destructive confirmation dialog state: focus transitions,
//! keyboard paths, guarded submission, and modal Tab containment.

use gpui::{Context, KeyDownEvent, Window};
use lattice_deck_model::{
    ChromeInput, DestructiveConfirmFrame, DestructiveTarget, ShellInput, WorkerId,
};

use super::DeckView;
use super::add_worker::is_tab;
use crate::render::context_menu::ContextMenuTarget;
use crate::render::destructive_confirm::{
    BACKDROP_SCOPE, CANCEL_SCOPE, CLOSE_SCOPE, CONFIRM_SCOPE, OVERLAY_SCOPE,
};

/// Coarse destructive-confirmation surface state for focus transitions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DestructiveConfirmView {
    /// No destructive confirmation dialog is shown.
    Closed,
    /// The destructive confirmation dialog is open for `(worker, target)`.
    Open {
        worker: WorkerId,
        target: DestructiveTarget,
        pending: bool,
    },
}

impl DestructiveConfirmView {
    /// Projects `frame` to its focus-relevant state.
    pub(super) fn of(frame: &DestructiveConfirmFrame) -> Self {
        match frame {
            DestructiveConfirmFrame::Closed => Self::Closed,
            DestructiveConfirmFrame::Dialog(dialog) => Self::Open {
                worker: dialog.worker().clone(),
                target: dialog.target().clone(),
                pending: dialog.pending(),
            },
        }
    }
}

impl DeckView {
    /// Applies destructive-confirmation focus transitions only when state changes.
    pub(super) fn advance_destructive_confirm_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = DestructiveConfirmView::of(self.frame.destructive_confirm());
        if next == self.destructive_confirm_surface {
            return;
        }
        let previous = std::mem::replace(&mut self.destructive_confirm_surface, next.clone());
        self.transition_destructive_confirm_focus(previous, next, window, cx);
    }

    fn transition_destructive_confirm_focus(
        &mut self,
        previous: DestructiveConfirmView,
        next: DestructiveConfirmView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match (&previous, &next) {
            (DestructiveConfirmView::Closed, DestructiveConfirmView::Open { .. }) => {
                self.destructive_confirm_return_focus =
                    self.capture_modal_return_focus(window, is_destructive_confirm_scope);
                // Default focus to Cancel so accidental Enter cannot trigger removal.
                self.focus_scope(CANCEL_SCOPE, window, cx);
            }
            (
                DestructiveConfirmView::Open {
                    worker: prev_w,
                    target: prev_t,
                    ..
                },
                DestructiveConfirmView::Open {
                    worker: next_w,
                    target: next_t,
                    ..
                },
            ) if (prev_w, prev_t) != (next_w, next_t) => {
                self.focus_scope(CANCEL_SCOPE, window, cx);
            }
            (
                DestructiveConfirmView::Open { pending: false, .. },
                DestructiveConfirmView::Open { pending: true, .. },
            ) => {
                if self.inputs.focused_scope(window).as_deref() == Some(CONFIRM_SCOPE) {
                    self.focus_scope(CANCEL_SCOPE, window, cx);
                }
            }
            (DestructiveConfirmView::Open { .. }, DestructiveConfirmView::Closed) => {
                self.destructive_confirm_restore_focus = true;
            }
            _ => {}
        }
    }

    /// Restores focus after the closing frame rendered.
    pub(super) fn apply_destructive_confirm_focus_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.destructive_confirm_restore_focus) {
            return;
        }
        let stored = self.destructive_confirm_return_focus.take();
        self.restore_modal_focus(stored, window, cx);
    }

    /// Opens the force-kill confirmation (WS-19, WS-60) of the tab whose menu
    /// is open, else of the active tab (PSA-20); does nothing in settings.
    pub(crate) fn open_force_kill_confirm(&mut self, cx: &mut Context<Self>) {
        if self.settings_mode.is_some() {
            return;
        }
        let Some(id) = self.force_kill_tab() else {
            return;
        };
        let target = DestructiveTarget::TabKill { id };
        self.context_menu = None;
        let open = ShellInput::Chrome(ChromeInput::OpenDestructiveConfirm(target));
        let _delivery = self.emit(open, cx);
    }

    fn force_kill_tab(&self) -> Option<String> {
        match self.context_menu.as_ref().map(|menu| &menu.target) {
            Some(ContextMenuTarget::Tab { id, .. }) => Some(id.clone()),
            // Its panes are in another window (WN-5).
            _ => (self.frame.workspace().active_tab())
                .filter(|tab| !tab.elsewhere())
                .map(|tab| tab.id().to_owned()),
        }
    }

    /// Confirms the destructive action unless already in flight (PSA-13).
    pub(crate) fn submit_destructive_confirm(&mut self, cx: &mut Context<Self>) {
        if self.destructive_confirm_pending() {
            return;
        }
        let _delivery = self.emit(
            ShellInput::Chrome(ChromeInput::SubmitDestructiveConfirm),
            cx,
        );
    }

    /// Closes the destructive confirmation dialog without rolling back (PSA-14).
    pub(crate) fn close_destructive_confirm(&mut self, cx: &mut Context<Self>) {
        let _delivery = self.emit(ShellInput::Chrome(ChromeInput::CloseDestructiveConfirm), cx);
    }

    fn destructive_confirm_pending(&self) -> bool {
        matches!(
            self.frame.destructive_confirm(),
            DestructiveConfirmFrame::Dialog(dialog) if dialog.pending()
        )
    }

    /// Overlay key path: Escape closes, Tab cycles confirmation controls only.
    pub(crate) fn key_down_destructive_confirm_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.close_destructive_confirm(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_destructive_confirm(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn tab_destructive_confirm(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = self.destructive_confirm_tab_scopes();
        self.cycle_focus_scopes(&scopes, backward, window, cx);
    }

    fn destructive_confirm_tab_scopes(&self) -> Vec<&'static str> {
        match self.frame.destructive_confirm() {
            DestructiveConfirmFrame::Closed => Vec::new(),
            DestructiveConfirmFrame::Dialog(dialog) => {
                let mut scopes = vec![CANCEL_SCOPE];
                if !dialog.pending() {
                    scopes.push(CONFIRM_SCOPE);
                }
                scopes.push(CLOSE_SCOPE);
                scopes
            }
        }
    }
}

fn is_destructive_confirm_scope(scope: &str) -> bool {
    matches!(
        scope,
        OVERLAY_SCOPE | BACKDROP_SCOPE | CLOSE_SCOPE | CANCEL_SCOPE | CONFIRM_SCOPE
    )
}
