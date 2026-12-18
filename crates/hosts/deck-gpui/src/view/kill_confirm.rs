//! Device-local confirmation state for destructive `⌘⇧W` tab force-kill (`WS-19`).

use gpui::{Context, KeyDownEvent, Window};

use super::DeckView;
use super::add_worker::is_tab;
use crate::render::SHELL_SCOPE;
use crate::render::kill_confirm::{CANCEL_SCOPE, CLOSE_SCOPE, CONFIRM_SCOPE, OVERLAY_SCOPE};

/// Confirmed target metadata for the open `Force kill tab?` dialog (`WS-19`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct KillTabConfirm {
    pub(crate) tab_id: String,
    pub(crate) tab_title: String,
    pub(crate) pane_count: usize,
}

impl DeckView {
    /// Opens explicit confirmation for force-killing the active workspace tab (`WS-19`).
    ///
    /// Never executes the kill immediately on `⌘⇧W`; does nothing when settings
    /// are active or no active tab exists.
    pub(crate) fn open_kill_tab_confirm(&mut self, cx: &mut Context<Self>) {
        if self.settings_mode.is_some() || self.kill_tab_confirm.is_some() {
            return;
        }
        let Some(tab) = self.frame.workspace().active_tab() else {
            return;
        };
        self.kill_tab_confirm = Some(KillTabConfirm {
            tab_id: tab.id().to_owned(),
            tab_title: tab.title().to_owned(),
            pane_count: tab.placements().len(),
        });
        self.context_menu = None;
        cx.notify();
    }

    /// Cancels the pending `Force kill tab?` confirmation without executing.
    pub(crate) fn cancel_kill_tab_confirm(&mut self, cx: &mut Context<Self>) {
        if self.kill_tab_confirm.take().is_some() {
            cx.notify();
        }
    }

    /// Executes the guarded tab force-kill only after explicit confirmation, then dismisses.
    pub(crate) fn confirm_kill_tab(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.kill_tab_confirm.take() else {
            return;
        };
        self.execute_force_kill_tab(&confirm);
        cx.notify();
    }

    /// Guarded destructive execution path for `ForceKillTab`.
    ///
    /// Tab force-kill worker RPC is a later-slice method outside `14-workspace-rpc.md`,
    /// so this guarded stub only runs after [`Self::confirm_kill_tab`] consumes an
    /// explicit confirmation state.
    fn execute_force_kill_tab(&mut self, confirm: &KillTabConfirm) {
        #[cfg(test)]
        self.confirmed_force_kills.push(confirm.tab_id.clone());
        let _ = confirm;
    }

    /// Applies confirmation-dialog focus transitions and drops stale confirmations
    /// if the targeted tab disappeared or settings opened.
    pub(super) fn advance_kill_tab_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(confirm) = self.kill_tab_confirm.as_ref() {
            let tab_present = self.settings_mode.is_none()
                && self
                    .frame
                    .workspace()
                    .selected_session()
                    .is_some_and(|session| {
                        session
                            .tabs()
                            .iter()
                            .any(|tab| tab.id() == confirm.tab_id && tab.active())
                    });
            if !tab_present {
                self.kill_tab_confirm = None;
            }
        }
        let next = self
            .kill_tab_confirm
            .as_ref()
            .map(|confirm| confirm.tab_id.clone());
        if next == self.kill_tab_surface {
            return;
        }
        let previous = self.kill_tab_surface.take();
        self.kill_tab_surface = next.clone();
        match (previous, next) {
            (None, Some(_)) => {
                self.kill_tab_return_focus = self
                    .inputs
                    .focused_scope(window)
                    .filter(|scope| !is_kill_confirm_scope(scope));
                // Default focus to Cancel so accidental Enter cannot execute a destructive kill.
                self.focus_scope(CANCEL_SCOPE, window, cx);
            }
            (Some(_), None) => {
                self.kill_tab_restore_focus = true;
            }
            _ => {}
        }
    }

    /// Restores focus after the confirmation overlay closes.
    pub(super) fn apply_kill_tab_focus_restore(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.kill_tab_restore_focus) {
            return;
        }
        let stored = self.kill_tab_return_focus.take();
        let target = stored
            .as_deref()
            .and_then(|scope| self.inputs.focus.get(scope).cloned())
            .or_else(|| self.inputs.focus.get(SHELL_SCOPE).cloned());
        if let Some(handle) = target {
            handle.focus(window, cx);
            return;
        }
        window.blur(cx);
    }

    /// Overlay key path: Escape cancels, Tab cycles confirmation controls only.
    pub(crate) fn key_down_kill_tab_overlay(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key == "escape" {
            self.cancel_kill_tab_confirm(cx);
            cx.stop_propagation();
        } else if is_tab(&event.keystroke) {
            self.tab_kill_confirm(event.keystroke.modifiers.shift, window, cx);
            cx.stop_propagation();
        }
    }

    pub(super) fn tab_kill_confirm(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scopes = [CANCEL_SCOPE, CONFIRM_SCOPE, CLOSE_SCOPE];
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
}

fn is_kill_confirm_scope(scope: &str) -> bool {
    matches!(
        scope,
        OVERLAY_SCOPE | CLOSE_SCOPE | CANCEL_SCOPE | CONFIRM_SCOPE
    )
}
