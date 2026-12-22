//! Terminal input, focus, and resize delivery on the GPUI deck view.
//!
//! Key, paste, and mouse events retain their order, and any pending resize for
//! the same terminal geometry is emitted first (IE-55, IE-57, IE-58, host input
//! targeting rules 4–6). Inputs flow through `DeckModel::route_input` via the
//! existing `InputSink`; nothing here predicts terminal output or state.

use gpui::{
    Context, KeyDownEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, Window,
};

use lattice_deck_model::{ChromeInput, ShellInput};
use lattice_input_events::{InputEvent, MouseAction, MouseButton as LatticeMouseButton};

use super::terminal_input::{
    TerminalKeyAction, map_mouse_button, map_terminal_keystroke, mouse_event, wheel_button,
};
use super::terminal_state::{TerminalInputTarget, TerminalMeasurement};
use super::{AddWorkerView, AppPickerView, DestructiveConfirmView, ProjectCreateView, RenameView};
use crate::render::SHELL_SCOPE;
use crate::view::DeckView;

impl DeckView {
    /// Handles one key-down or auto-repeat while the terminal surface is focused.
    ///
    /// A key press maps to `Key`; the platform paste chord reads the clipboard
    /// and emits `Paste`; reserved deck chords stop before the pane (IN-9).
    pub(crate) fn terminal_key_down(
        &mut self,
        target: &TerminalInputTarget,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        if self.defer_text_key(&event.keystroke, cx) {
            return;
        }
        let macos = cx.platform_info().is_mac();
        let held = self.held_keys(cx);
        match map_terminal_keystroke(&event.keystroke, macos, self.shortcuts(), held) {
            TerminalKeyAction::Key(input) => {
                self.deliver_terminal(target, input, cx);
                cx.stop_propagation();
            }
            TerminalKeyAction::Paste => {
                let text = cx.read_from_clipboard().and_then(|item| item.text());
                if let Some(text) = text {
                    self.deliver_terminal(target, InputEvent::Paste { text }, cx);
                }
                cx.stop_propagation();
            }
            TerminalKeyAction::ChromeConsumed => {
                let _ = self.dispatch_chrome_chord(&event.keystroke, cx);
                cx.stop_propagation();
            }
            TerminalKeyAction::Ignored => {}
        }
    }

    /// Handles pointer press on the terminal surface.
    pub(crate) fn terminal_mouse_down(
        &mut self,
        target: &TerminalInputTarget,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_terminal_handle(&target.scope, window, cx);
        self.ensure_terminal_focus(target, cx);
        let Some(button) = map_mouse_button(event.button) else {
            return;
        };
        let Some((col, row)) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        let input = mouse_event(MouseAction::Press, button, col, row, &event.modifiers);
        self.deliver_terminal(target, input, cx);
        cx.stop_propagation();
    }

    /// Handles pointer release on the focused terminal surface.
    pub(crate) fn terminal_mouse_up(
        &mut self,
        target: &TerminalInputTarget,
        event: &MouseUpEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.inputs.terminals.is_focused(&target.scope) {
            return;
        }
        let Some(button) = map_mouse_button(event.button) else {
            return;
        };
        let Some((col, row)) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        self.flush_terminal_resize(target, cx);
        let input = mouse_event(MouseAction::Release, button, col, row, &event.modifiers);
        let _delivery = self.emit(target.viewer(input), cx);
        cx.stop_propagation();
    }

    /// Handles pointer motion over the focused terminal surface.
    pub(crate) fn terminal_mouse_move(
        &mut self,
        target: &TerminalInputTarget,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.inputs.terminals.is_focused(&target.scope) {
            return;
        }
        let Some((col, row)) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        self.flush_terminal_resize(target, cx);
        let button = event
            .pressed_button
            .and_then(map_mouse_button)
            .unwrap_or(LatticeMouseButton::None);
        let input = mouse_event(MouseAction::Motion, button, col, row, &event.modifiers);
        let _delivery = self.emit(target.viewer(input), cx);
    }

    /// Handles wheel scrolling over the focused terminal surface.
    pub(crate) fn terminal_mouse_scroll(
        &mut self,
        target: &TerminalInputTarget,
        event: &ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.inputs.terminals.is_focused(&target.scope) {
            return;
        }
        let (dx, dy) = scroll_delta(&event.delta);
        let Some(button) = wheel_button(dx, dy) else {
            return;
        };
        let Some((col, row)) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        self.flush_terminal_resize(target, cx);
        let input = mouse_event(MouseAction::Wheel, button, col, row, &event.modifiers);
        let _delivery = self.emit(target.viewer(input), cx);
        cx.stop_propagation();
    }

    /// Stores one layout measurement and emits any coalesced resize.
    ///
    /// A deferred prepaint callback can arrive after its terminal disappeared;
    /// measurements for a scope not rendered in the current frame are ignored.
    pub(crate) fn terminal_measured(
        &mut self,
        target: &TerminalInputTarget,
        measurement: TerminalMeasurement,
        cx: &mut Context<Self>,
    ) {
        if !self.inputs.seen.contains(&target.scope)
            || !self.inputs.terminals.contains(&target.scope)
        {
            return;
        }
        self.inputs
            .terminals
            .record_measurement(target, measurement);
        self.flush_terminal_resize(target, cx);
    }

    /// Delivers one terminal event after focusing its placement and flushing resize.
    pub(super) fn deliver_terminal(
        &mut self,
        target: &TerminalInputTarget,
        input: InputEvent,
        cx: &mut Context<Self>,
    ) {
        self.ensure_terminal_focus(target, cx);
        self.flush_terminal_resize(target, cx);
        let _delivery = self.emit(target.viewer(input), cx);
    }

    fn ensure_terminal_focus(&mut self, target: &TerminalInputTarget, cx: &mut Context<Self>) {
        if self.inputs.terminals.is_focused(&target.scope) {
            return;
        }
        if let Some(placement) = target.placement.clone() {
            let focus = ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: placement,
            });
            let _delivery = self.emit(focus, cx);
        }
        self.inputs.terminals.mark_focused(target);
        self.flush_terminal_resize(target, cx);
    }

    fn flush_terminal_resize(&mut self, target: &TerminalInputTarget, cx: &mut Context<Self>) {
        let Some(cells) = self.inputs.terminals.take_pending_resize(&target.scope) else {
            return;
        };
        let input = InputEvent::Resize {
            cols: cells.cols,
            rows: cells.rows,
        };
        let _delivery = self.emit(target.viewer(input), cx);
    }

    fn terminal_cell(&self, scope: &str, position: Point<Pixels>) -> Option<(u32, u32)> {
        let geometry = self.inputs.terminals.geometry(scope)?;
        geometry.cell_at(position.x.as_f32(), position.y.as_f32())
    }

    /// Restores keyboard focus to `placement_id`, emitting `FocusPlacement` when needed.
    pub(crate) fn focus_placement(
        &mut self,
        placement_id: &str,
        already_focused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !already_focused && !self.is_placement_focused(placement_id) {
            let focus = ShellInput::Chrome(ChromeInput::FocusPlacement {
                placement_id: placement_id.to_owned(),
            });
            let _delivery = self.emit(focus, cx);
        }
        if let Some(scope) = self
            .inputs
            .terminals
            .scope_for_placement(placement_id, &self.inputs.seen)
            .map(str::to_owned)
        {
            self.focus_terminal_handle(&scope, window, cx);
            return;
        }
        self.last_focused_terminal = None;
        if let Some(handle) = self.inputs.focus.get(SHELL_SCOPE).cloned()
            && !handle.is_focused(window)
        {
            handle.focus(window, cx);
        }
    }

    /// Restores GPUI keyboard focus to the active tab's already-focused terminal
    /// placement without emitting `ChromeInput::FocusPlacement`.
    pub(crate) fn restore_focused_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.any_modal_open() {
            return;
        }
        let Some(placement_id) = self.frame.workspace().active_tab().and_then(|tab| {
            tab.placements()
                .iter()
                .find(|placement| placement.focused())
                .map(|placement| placement.id().to_owned())
        }) else {
            return;
        };
        if let Some(scope) = self
            .inputs
            .terminals
            .scope_for_placement(&placement_id, &self.inputs.seen)
            .map(str::to_owned)
        {
            self.focus_terminal_handle(&scope, window, cx);
        } else {
            self.last_focused_terminal = None;
            cx.notify();
        }
    }

    fn focus_terminal_handle(&mut self, scope: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.inputs.focus.get(scope).cloned()
            && !handle.is_focused(window)
        {
            handle.focus(window, cx);
        }
        self.last_focused_terminal = Some(scope.to_owned());
    }

    fn is_placement_focused(&self, placement_id: &str) -> bool {
        self.frame.workspace().active_tab().is_some_and(|tab| {
            tab.placements()
                .iter()
                .any(|placement| placement.id() == placement_id && placement.focused())
        })
    }

    /// Moves GPUI focus to the focused placement's rendered terminal scope,
    /// and back to the shell when focus leaves a terminal placement.
    ///
    /// Tracking the rendered terminal scope (rather than only the placement id)
    /// also focuses a terminal that arrives after a loading header focus, or a
    /// terminal recreated under a new scope in the same placement.
    pub(crate) fn apply_terminal_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.frame.workspace().active_tab().and_then(|tab| {
            tab.placements()
                .iter()
                .find(|placement| placement.focused())
                .map(|placement| placement.id().to_owned())
        });
        let target = current.and_then(|placement| {
            self.inputs
                .terminals
                .scope_for_placement(&placement, &self.inputs.seen)
                .map(str::to_owned)
        });
        if target == self.last_focused_terminal {
            return;
        }
        if self.any_modal_open() {
            return;
        }
        self.last_focused_terminal = target.clone();
        if let Some(scope) = target {
            if let Some(handle) = self.inputs.focus.get(&scope).cloned()
                && !handle.is_focused(window)
            {
                handle.focus(window, cx);
            }
            return;
        }
        let terminal_focused = self
            .inputs
            .focused_scope(window)
            .is_some_and(|scope| self.inputs.terminals.contains(&scope));
        if terminal_focused && let Some(handle) = self.inputs.focus.get(SHELL_SCOPE).cloned() {
            handle.focus(window, cx);
        }
    }

    fn any_modal_open(&self) -> bool {
        self.add_worker_surface != AddWorkerView::Closed
            || self.project_create_surface != ProjectCreateView::Closed
            || self.app_picker_surface != AppPickerView::Closed
            || self.rename_surface != RenameView::Closed
            || self.destructive_confirm_surface != DestructiveConfirmView::Closed
            || self.context_menu.is_some()
    }
}

fn scroll_delta(delta: &ScrollDelta) -> (f32, f32) {
    match delta {
        ScrollDelta::Pixels(point) => (point.x.as_f32(), point.y.as_f32()),
        ScrollDelta::Lines(point) => (point.x, point.y),
    }
}
