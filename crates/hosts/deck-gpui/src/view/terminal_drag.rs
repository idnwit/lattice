//! Pointer drags of a terminal (VT-71 to VT-79, IE-65): the press that starts
//! one, motion per cell, the edge clamp, the drag-scroll repeat, and every way
//! a drag ends.

use std::time::Duration;

use gpui::{
    Context, DispatchPhase, Entity, Modifiers, MouseButton as GpuiMouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Task, Window,
};
use lattice_deck_model::{ShellInput, WorkerId};
use lattice_input_events::{InputEvent, MouseAction, MouseButton};

use super::DeckView;
use super::overlays::active_worker;
use super::terminal_input::{CellGrid, map_mouse_button, mouse_event};
use super::terminal_state::TerminalInputTarget;

/// Time between repeated wheel events of a drag (VT-73).
pub(crate) const DRAG_SCROLL_INTERVAL: Duration = Duration::from_millis(50);

/// Wheel events of a drag per interval (VT-73).
pub(crate) const DRAG_SCROLL_WHEELS: usize = 3;

/// Device-local pointer state of the terminals.
#[derive(Default)]
pub(crate) struct PointerState {
    drag: Option<Drag>,
    /// Scope and cell of the last reported pointer position.
    reported: Option<(String, (u32, u32))>,
}

/// Buttons pressed inside one terminal grid and not yet released.
struct Drag {
    target: TerminalInputTarget,
    /// Scopes repeat across workers (ID-36), so a drag keeps its own.
    worker: Option<WorkerId>,
    held: Vec<MouseButton>,
    cell: (u32, u32),
    modifiers: Modifiers,
    /// The pointer is off the grid.
    outside: bool,
    repeat: Option<Repeat>,
}

/// The running drag scroll; dropping it stops the timer.
struct Repeat {
    wheel: MouseButton,
    _timer: Task<()>,
}

impl CellGrid {
    /// The grid cell nearest to a window point (VT-72).
    pub(crate) fn nearest_cell(&self, x: f32, y: f32) -> (u32, u32) {
        let clamp = |offset: f32, size: f32, count: u32| {
            let last = count.saturating_sub(1);
            // A negative or non-finite offset saturates to the first cell.
            ((offset / size).floor() as u32).min(last)
        };
        (
            clamp(x - self.origin_x, self.cell_w, self.cols),
            clamp(y - self.origin_y, self.cell_h, self.rows),
        )
    }

    /// Whether a window point is on the grid.
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        let within = |offset: f32, size: f32| offset >= 0.0 && offset < size;
        within(x - self.origin_x, self.cell_w * self.cols as f32)
            && within(y - self.origin_y, self.cell_h * self.rows as f32)
    }

    /// The wheel a drag at height `y` repeats; none level with the grid.
    pub(crate) fn drag_wheel(&self, y: f32) -> Option<MouseButton> {
        if y < self.origin_y {
            Some(MouseButton::WheelUp)
        } else if y >= self.origin_y + self.cell_h * self.rows as f32 {
            Some(MouseButton::WheelDown)
        } else {
            None
        }
    }
}

/// Follows the pointer and the releases anywhere, so a drag keeps working
/// outside its terminal and outside the window. Call during paint.
pub(crate) fn listen_for_drag(view: &Entity<DeckView>, scope: &str, window: &mut Window) {
    let (entity, owner) = (view.clone(), scope.to_owned());
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            entity.update(cx, |view, cx| view.drag_moved(&owner, event, cx));
        }
    });
    let (entity, owner) = (view.clone(), scope.to_owned());
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Capture {
            entity.update(cx, |view, cx| view.drag_released(&owner, event, cx));
        }
    });
}

impl DeckView {
    /// Handles a press on the terminal surface.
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
        let Some(cell) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        self.begin_drag(target, button, cell, event.modifiers, cx);
        let (col, row) = cell;
        let input = mouse_event(MouseAction::Press, button, col, row, &event.modifiers);
        self.deliver_terminal(target, input, cx);
        self.deliver_multi_press(target, event, cell, cx);
        cx.stop_propagation();
    }

    /// IE-65, IE-66: a second or third left click also names its count.
    fn deliver_multi_press(
        &mut self,
        target: &TerminalInputTarget,
        event: &MouseDownEvent,
        (col, row): (u32, u32),
        cx: &mut Context<Self>,
    ) {
        if event.button != GpuiMouseButton::Left
            || !self.inputs.terminals.is_viewport(&target.scope)
        {
            return;
        }
        let Ok(count @ (2 | 3)) = u32::try_from(event.click_count) else {
            return;
        };
        self.deliver_terminal(target, InputEvent::MultiPress { count, col, row }, cx);
    }

    fn begin_drag(
        &mut self,
        target: &TerminalInputTarget,
        button: MouseButton,
        cell: (u32, u32),
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        // A press on another terminal ends the drag of the first.
        let worker = active_worker(&self.frame).cloned();
        let other = |drag: &Drag| drag.target.scope != target.scope || drag.worker != worker;
        if self.inputs.pointer.drag.as_ref().is_some_and(other) {
            self.cancel_drag(cx);
        }
        self.inputs.pointer.reported = Some((target.scope.clone(), cell));
        if let Some(drag) = &mut self.inputs.pointer.drag {
            if !drag.held.contains(&button) {
                drag.held.push(button);
            }
            return;
        }
        self.inputs.pointer.drag = Some(Drag {
            target: target.clone(),
            worker,
            held: vec![button],
            cell,
            modifiers,
            outside: false,
            repeat: None,
        });
    }

    /// Motion over the terminal while no drag holds the pointer (VT-71).
    pub(crate) fn terminal_mouse_move(
        &mut self,
        target: &TerminalInputTarget,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        // A button down that no drag owns started elsewhere (VT-81).
        if self.inputs.pointer.drag.is_some()
            || event.pressed_button.is_some()
            || !self.inputs.terminals.is_focused(&target.scope)
        {
            return;
        }
        let Some(cell) = self.terminal_cell(&target.scope, event.position) else {
            return;
        };
        let reported = Some((target.scope.clone(), cell));
        if self.inputs.pointer.reported == reported {
            return;
        }
        self.inputs.pointer.reported = reported;
        self.flush_terminal_resize(target, cx);
        let input = mouse_event(
            MouseAction::Motion,
            MouseButton::None,
            cell.0,
            cell.1,
            &event.modifiers,
        );
        let _delivery = self.emit(target.viewer(input), cx);
    }

    fn drag_moved(&mut self, scope: &str, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = &self.inputs.pointer.drag else {
            return;
        };
        if drag.target.scope != scope {
            return;
        }
        // The release never arrived (VT-78).
        if event.pressed_button.is_none() {
            self.cancel_drag(cx);
            return;
        }
        let Some((cell, outside, wheel)) = self.drag_position(scope, event.position) else {
            return;
        };
        self.repeat_wheel(wheel, cx);
        let Some(drag) = &mut self.inputs.pointer.drag else {
            return;
        };
        drag.modifiers = event.modifiers;
        // Leaving the grid is motion even within one cell (VT-71).
        let left = outside && !drag.outside;
        drag.outside = outside;
        if drag.cell == cell && !left {
            return;
        }
        drag.cell = cell;
        let (target, worker) = (drag.target.clone(), drag.worker.clone());
        let button = event
            .pressed_button
            .and_then(map_mouse_button)
            .unwrap_or(MouseButton::None);
        self.inputs.pointer.reported = Some((target.scope.clone(), cell));
        self.flush_terminal_resize(&target, cx);
        let input = mouse_event(
            MouseAction::Motion,
            button,
            cell.0,
            cell.1,
            &event.modifiers,
        );
        let input = self.drag_input(&target, worker.as_ref(), input);
        let _delivery = self.emit(input, cx);
    }

    /// Names the drag's worker once another is the active one.
    fn drag_input(
        &self,
        target: &TerminalInputTarget,
        worker: Option<&WorkerId>,
        event: InputEvent,
    ) -> ShellInput {
        match (target.viewer(event), worker) {
            (ShellInput::Viewer(input), Some(worker))
                if Some(worker) != active_worker(&self.frame) =>
            {
                ShellInput::Viewer(input.on_worker(worker.clone()))
            }
            (input, _) => input,
        }
    }

    fn drag_position(
        &self,
        scope: &str,
        position: Point<Pixels>,
    ) -> Option<((u32, u32), bool, Option<MouseButton>)> {
        let grid = self.inputs.terminals.geometry(scope)?.grid();
        let (x, y) = (position.x.as_f32(), position.y.as_f32());
        Some((
            grid.nearest_cell(x, y),
            !grid.contains(x, y),
            grid.drag_wheel(y),
        ))
    }

    /// Ends the drag of a released button, at its cell (VT-72, VT-77).
    fn drag_released(&mut self, scope: &str, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(button) = map_mouse_button(event.button) else {
            return;
        };
        let position = self.drag_position(scope, event.position);
        let Some(drag) = &mut self.inputs.pointer.drag else {
            return;
        };
        if drag.target.scope != scope || !drag.held.contains(&button) {
            return;
        }
        drag.held.retain(|held| *held != button);
        let cell = position.map_or(drag.cell, |(cell, ..)| cell);
        let (target, worker) = (drag.target.clone(), drag.worker.clone());
        if drag.held.is_empty() {
            self.inputs.pointer.drag = None;
        }
        self.inputs.pointer.reported = Some((target.scope.clone(), cell));
        self.flush_terminal_resize(&target, cx);
        let input = mouse_event(
            MouseAction::Release,
            button,
            cell.0,
            cell.1,
            &event.modifiers,
        );
        let input = self.drag_input(&target, worker.as_ref(), input);
        let _delivery = self.emit(input, cx);
    }

    /// Ends a drag that gets no release of its own (VT-78).
    pub(crate) fn cancel_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.inputs.pointer.drag.take() {
            self.release_drag(drag, cx);
        }
    }

    fn release_drag(&mut self, drag: Drag, cx: &mut Context<Self>) {
        let (col, row) = drag.cell;
        for &button in &drag.held {
            let input = mouse_event(MouseAction::Release, button, col, row, &drag.modifiers);
            let input = self.drag_input(&drag.target, drag.worker.as_ref(), input);
            let _delivery = self.emit(input, cx);
        }
    }

    /// Ends a drag whose terminal the last render dropped or unfocused
    /// (VT-79); the release waits for the render to finish.
    pub(crate) fn reconcile_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = &self.inputs.pointer.drag else {
            return;
        };
        let scope = &drag.target.scope;
        if drag.worker.as_ref() == active_worker(&self.frame)
            && self.inputs.seen.contains(scope)
            && self.inputs.terminals.is_focused(scope)
        {
            return;
        }
        let Some(drag) = self.inputs.pointer.drag.take() else {
            return;
        };
        let view = cx.entity();
        cx.defer(move |cx| view.update(cx, |view, cx| view.release_drag(drag, cx)));
    }

    /// Starts, turns, or stops the drag-scroll timer (VT-73).
    fn repeat_wheel(&mut self, wheel: Option<MouseButton>, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.inputs.pointer.drag else {
            return;
        };
        if drag.repeat.as_ref().map(|repeat| repeat.wheel) == wheel {
            return;
        }
        drag.repeat = wheel.map(|wheel| Repeat {
            wheel,
            _timer: cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor().timer(DRAG_SCROLL_INTERVAL).await;
                    if view.update(cx, |view, cx| view.drag_tick(cx)).is_err() {
                        return;
                    }
                }
            }),
        });
    }

    /// The wheel events of one interval, only while the node has a selection
    /// (VT-73, VT-74).
    fn drag_tick(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = &self.inputs.pointer.drag else {
            return;
        };
        let Some(wheel) = drag.repeat.as_ref().map(|repeat| repeat.wheel) else {
            return;
        };
        if !self.inputs.terminals.has_selection(&drag.target.scope) {
            return;
        }
        let (col, row) = drag.cell;
        let input = mouse_event(MouseAction::Wheel, wheel, col, row, &drag.modifiers);
        let input = self.drag_input(&drag.target, drag.worker.as_ref(), input);
        for _ in 0..DRAG_SCROLL_WHEELS {
            let _delivery = self.emit(input.clone(), cx);
        }
    }
}
