//! Applies one decoded input event: local state and intents.

use lattice_input_events::{InputEvent, InputEventRecord, KeyName, MouseAction, MouseButton};

use super::copy::{CopyJob, CopyStep, TOO_LARGE_NOTICE};
use super::routing::{
    Gesture, KeyRoute, Modes, Mods, MouseRoute, Scroll, WHEEL_ROWS, route_key, route_mouse,
};
use super::selection::{self, Point, Selection};
use super::units::{Drag, Unit};
use super::viewport::Position;
use super::{KEY_TERMINAL, Outputs, ViewerAction, ViewerLogic};
use crate::rpc::{
    KeyAction, TermKeyRequest, TermMouseRequest, TermPasteRequest, TermResizeRequest,
};

impl ViewerLogic {
    /// Handles one decoded input event.
    pub fn handle(&mut self, record: &InputEventRecord) -> Outputs {
        let mut out = Outputs::default();
        if record.key == KEY_TERMINAL {
            self.dispatch(&record.event, &mut out);
        }
        self.watch_selection();
        self.report_lost_copy(&mut out);
        out.query = self.next_query();
        out
    }

    fn dispatch(&mut self, event: &InputEvent, out: &mut Outputs) {
        match event {
            InputEvent::Key {
                name,
                shift,
                ctrl,
                alt,
                meta,
            } => {
                let mods = Mods {
                    shift: *shift,
                    ctrl: *ctrl,
                    alt: *alt,
                    meta: *meta,
                };
                self.key(name, mods, out);
            }
            InputEvent::Paste { text } => {
                // TV-55: the user moved on.
                self.lose_copy();
                self.position = Position::Live;
                let payload = TermPasteRequest::new(text.clone()).encode();
                out.actions.push(ViewerAction {
                    method: "paste",
                    payload,
                });
            }
            InputEvent::Mouse { .. } => self.mouse(event, out),
            InputEvent::Resize { cols, rows } => out.actions.push(ViewerAction {
                method: "resize",
                payload: TermResizeRequest::new(*cols, *rows).encode(),
            }),
            // TV-10: activating the scroll indicator.
            InputEvent::Press => self.position = Position::Live,
            InputEvent::MultiPress { count, col, row } => self.multi_press(*count, *col, *row),
            InputEvent::Submit { .. } => {}
        }
    }

    fn key(&mut self, name: &KeyName, mods: Mods, out: &mut Outputs) {
        let page = u64::from(self.size().1.saturating_sub(1).max(1));
        match route_key(name, mods, self.frame().alternate, page) {
            KeyRoute::Copy => self.start_copy(out),
            KeyRoute::Scroll(scroll) => self.scroll(scroll),
            KeyRoute::Deliver => {
                self.lose_copy();
                self.position = Position::Live;
                self.clear_selection();
                out.actions.push(key_action(name.clone(), mods));
            }
        }
    }

    fn scroll(&mut self, scroll: Scroll) {
        self.position = self.position.scrolled(scroll, self.frame());
    }

    fn mouse(&mut self, event: &InputEvent, out: &mut Outputs) {
        let InputEvent::Mouse {
            action,
            button,
            col,
            row,
            shift,
            ctrl,
            alt,
            meta,
        } = *event
        else {
            return;
        };
        let modes = Modes {
            mouse: self
                .state
                .as_ref()
                .is_some_and(|state| state.mouse_mode() != "none"),
            alternate: self.frame().alternate,
        };
        if action == MouseAction::Motion && button == MouseButton::None {
            self.release_lost(event, modes, out);
        }
        let held = self.held.contains(&button);
        let route = route_mouse(action, button, shift, modes, self.drag.is_some(), held);
        if action == MouseAction::Release {
            self.held.retain(|other| *other != button);
        }
        if action == MouseAction::Press {
            self.lose_copy();
            if !matches!(route, MouseRoute::Select(_)) {
                self.clear_selection();
            }
        }
        match route {
            MouseRoute::Intent => {
                let request =
                    TermMouseRequest::new(action, button, col, row, shift, ctrl, alt, meta);
                if action == MouseAction::Press && !held {
                    self.held.push(button);
                }
                out.actions.push(mouse_action(&request));
            }
            MouseRoute::Scroll(scroll) => self.scroll(scroll),
            MouseRoute::Arrows(arrow) => {
                let action = key_action(arrow.key(), Mods::default());
                out.actions
                    .extend(std::iter::repeat_n(action, WHEEL_ROWS as usize));
            }
            MouseRoute::Select(gesture) => self.select(gesture, col, row),
            MouseRoute::DragScroll(scroll) => self.drag_scroll(scroll, col, row),
            MouseRoute::Nothing => {}
        }
    }

    /// TV-59, TV-60: a motion with no button down means a release was lost.
    fn release_lost(&mut self, motion: &InputEvent, modes: Modes, out: &mut Outputs) {
        let InputEvent::Mouse {
            col,
            row,
            shift,
            ctrl,
            alt,
            meta,
            ..
        } = *motion
        else {
            return;
        };
        self.drag = None;
        let owed = std::mem::take(&mut self.held);
        for held in owed.into_iter().filter(|_| modes.mouse) {
            let release = MouseAction::Release;
            let request = TermMouseRequest::new(release, held, col, row, shift, ctrl, alt, meta);
            out.actions.push(mouse_action(&request));
        }
    }

    /// The shown cell at `(col, row)`, clamped into the grid.
    fn point(&self, col: u32, row: u32) -> Option<Point> {
        let (cols, rows) = self.size();
        (cols > 0 && rows > 0).then(|| Point {
            row: self.position.top(self.frame()) + u64::from(row.min(rows - 1)),
            col: col.min(cols - 1),
        })
    }

    fn select(&mut self, gesture: Gesture, col: u32, row: u32) {
        let Some(point) = self.point(col, row) else {
            return;
        };
        let cell = |anchor| Drag {
            anchor,
            unit: Unit::Cell,
        };
        match gesture {
            Gesture::Press { extend } => match self.selection {
                Some(current) if extend => {
                    self.drag = Some(cell(current.anchor));
                    self.selection = Some(Selection {
                        anchor: current.anchor,
                        head: point,
                    });
                }
                _ => {
                    self.clear_selection();
                    self.drag = Some(cell(point));
                }
            },
            // The host repeats the press cell only when the drag left the
            // grid (VT-71), so that motion selects it.
            Gesture::Motion => match self.drag {
                Some(drag) if drag.anchor == point => {
                    self.selection = Some(self.span(drag, point));
                }
                _ => self.drag_to(point),
            },
            Gesture::Release => {
                self.drag_to(point);
                self.drag = None;
            }
        }
    }

    /// Without a motion, a selection of cells needs another cell.
    fn drag_to(&mut self, head: Point) {
        let Some(drag) = self.drag else {
            return;
        };
        let cell = |point: Point| {
            let start = selection::cell_start(self.row(point.row), point.col);
            (point.row, start)
        };
        if drag.unit != Unit::Cell || self.selection.is_some() || cell(drag.anchor) != cell(head) {
            self.selection = Some(self.span(drag, head));
        }
    }

    /// TV-24: the wheel of a drag scrolls, then moves the head to its cell.
    fn drag_scroll(&mut self, scroll: Scroll, col: u32, row: u32) {
        self.scroll(scroll);
        if let Some(point) = self.point(col, row) {
            self.drag_to(point);
        }
    }

    /// TV-39, TV-40, TV-44: a double or triple click during a local drag.
    fn multi_press(&mut self, count: u32, col: u32, row: u32) {
        let (Some(_), Some(point)) = (self.drag, self.point(col, row)) else {
            return;
        };
        let unit = match count {
            2 if self.word_at(point).is_some() => Unit::Word,
            3 => Unit::Line,
            _ => return,
        };
        let drag = Drag {
            anchor: point,
            unit,
        };
        self.drag = Some(drag);
        self.selection = Some(self.span(drag, point));
    }

    /// TV-28, TV-29, TV-31: gathers the selected rows, then writes them.
    fn start_copy(&mut self, out: &mut Outputs) {
        let Some(selection) = self.selection else {
            return;
        };
        let (start, end) = selection.ordered();
        self.copies += 1;
        let mut job = CopyJob::new(self.copies, selection);
        // TV-31: only screen rows are current; history is read again.
        for id in start.row.max(self.frame().first_live())..=end.row {
            if let Some(row) = self.gathered(id) {
                job.add(id, row);
            }
        }
        self.copy = Some(job);
        self.advance_copy(out);
    }

    /// Finishes the copy in progress when all of its rows are gathered.
    pub(super) fn advance_copy(&mut self, out: &mut Outputs) {
        match self.copy.as_ref().map(CopyJob::step) {
            Some(CopyStep::Write(text)) => {
                // TV-45: blanks alone would only destroy the clipboard.
                let blank = text.chars().all(|cell| cell == ' ' || cell == '\n');
                out.clipboard = (!blank).then_some(text);
                self.copy = None;
            }
            // TV-32: over the limit nothing is written.
            Some(CopyStep::TooLarge) => {
                out.notice = Some(TOO_LARGE_NOTICE);
                self.copy = None;
            }
            Some(CopyStep::Fetch(_)) | None => {}
        }
    }
}

fn mouse_action(request: &TermMouseRequest) -> ViewerAction {
    ViewerAction {
        method: "mouse",
        payload: request.encode(),
    }
}

fn key_action(name: KeyName, mods: Mods) -> ViewerAction {
    let request = TermKeyRequest::new(
        name,
        KeyAction::Press,
        mods.shift,
        mods.ctrl,
        mods.alt,
        mods.meta,
    );
    ViewerAction {
        method: "key",
        payload: request.encode(),
    }
}
