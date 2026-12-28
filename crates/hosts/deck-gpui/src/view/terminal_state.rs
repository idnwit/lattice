//! Device-local terminal surface state: focus, measured geometry, pending
//! resize coalescing, and last-emitted cells.

use std::collections::{BTreeMap, BTreeSet};

use gpui::ScrollEvent;
use lattice_deck_model::{ShellInput, ShellSurface, ViewerInput, WorkerId};
use lattice_input_events::{InputEvent, MouseButton};
use lattice_workspace::InstanceId;

use crate::describe::terminal::measure_terminal_cells;
use crate::view::terminal_input::{CellGrid, cell_at};
use crate::view::terminal_scroll::{ScrollRest, ScrollSpeed};

/// One rendered terminal node as an input target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TerminalInputTarget {
    /// Device-local identity: surface, instance, placement, and node lineage.
    pub(crate) scope: String,
    /// Target instance.
    pub(crate) instance: InstanceId,
    /// Surface the terminal lives in.
    pub(crate) surface: ShellSurface,
    /// View-node key; the record key must match the Terminal node key.
    pub(crate) key: String,
    /// Placement showing the terminal, when it belongs to a workspace pane.
    pub(crate) placement: Option<String>,
}

impl TerminalInputTarget {
    /// Builds the viewer input addressed to this terminal node.
    pub(crate) fn viewer(&self, event: InputEvent) -> ShellInput {
        ShellInput::Viewer(ViewerInput::new(
            self.instance.clone(),
            self.surface,
            self.key.clone(),
            event,
        ))
    }
}

/// Measured terminal cell counts, coalesced to the latest geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellCount {
    /// Column count clamped to `MAX_TERMINAL_COLS`.
    pub(crate) cols: u32,
    /// Row count clamped to `MAX_TERMINAL_ROWS`.
    pub(crate) rows: u32,
}

/// Measurement delivered by the terminal surface's layout prepaint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TerminalMeasurement {
    /// Surface origin x, in window points.
    pub(crate) origin_x: f32,
    /// Surface origin y, in window points.
    pub(crate) origin_y: f32,
    /// Available surface width, in points.
    pub(crate) width: f32,
    /// Available surface height, in points.
    pub(crate) height: f32,
    /// Resolved terminal font size.
    pub(crate) font_size: u32,
    /// Cell width derived from the font size.
    pub(crate) cell_w: f32,
    /// Cell height derived from the font size.
    pub(crate) cell_h: f32,
    /// Widget grid column count, for pointer bounds.
    pub(crate) cols: u32,
    /// Widget grid row count, for pointer bounds.
    pub(crate) rows: u32,
}

impl TerminalMeasurement {
    /// Measures available points into clamped terminal cells (IE-57).
    pub(crate) fn measured(&self) -> CellCount {
        let (cols, rows) = measure_terminal_cells(self.width, self.height, self.font_size);
        CellCount { cols, rows }
    }
}

/// Last measured terminal surface geometry and cell metrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TerminalGeometry {
    grid: CellGrid,
    measured: CellCount,
}

impl TerminalGeometry {
    fn new(measurement: TerminalMeasurement, measured: CellCount) -> Self {
        Self {
            grid: CellGrid {
                origin_x: measurement.origin_x,
                origin_y: measurement.origin_y,
                cell_w: measurement.cell_w,
                cell_h: measurement.cell_h,
                cols: measurement.cols,
                rows: measurement.rows,
            },
            measured,
        }
    }

    /// The measured cell box.
    pub(crate) const fn grid(&self) -> &CellGrid {
        &self.grid
    }

    /// Maps a window point into a zero-based cell inside the grid.
    pub(crate) fn cell_at(&self, x: f32, y: f32) -> Option<(u32, u32)> {
        cell_at(x, y, &self.grid)
    }
}

#[derive(Default)]
struct TerminalRuntime {
    placement: Option<String>,
    committed: Option<CellCount>,
    focused: bool,
    focus_gain: bool,
    commit_resize: bool,
    geometry: Option<TerminalGeometry>,
    /// `TerminalView` only: whether its last tree had a selection.
    selection: Option<bool>,
    pending_resize: Option<CellCount>,
    last_sent: Option<CellCount>,
    scroll: ScrollRest,
}

/// Terminal states of every rendered terminal surface.
#[derive(Default)]
pub(crate) struct TerminalStates {
    entries: BTreeMap<String, TerminalRuntime>,
    /// Worker whose terminals the last frame rendered.
    worker: Option<WorkerId>,
    /// Scroll speed of every terminal (VT-98).
    scroll_speed: ScrollSpeed,
}

impl TerminalStates {
    /// Observes the placement focus and committed widget size of one rendered
    /// terminal.
    ///
    /// Losing focus clears pending work; gaining focus schedules a resize of
    /// the measured cells (host input targeting rule 5). A fresh committed
    /// widget size that differs from the last emitted resize schedules another
    /// measured resize, while a commit matching the last emitted resize stays
    /// suppressed.
    pub(crate) fn sync(
        &mut self,
        target: &TerminalInputTarget,
        focused: bool,
        committed: CellCount,
    ) {
        let runtime = self.entries.entry(target.scope.clone()).or_default();
        runtime.placement = target.placement.clone();
        if runtime.committed != Some(committed) {
            runtime.committed = Some(committed);
            if runtime.last_sent == Some(committed) {
                runtime.commit_resize = false;
            } else {
                runtime.last_sent = None;
                runtime.commit_resize = runtime.focused || focused;
            }
        }
        if runtime.focused == focused {
            return;
        }
        runtime.focused = focused;
        if focused {
            runtime.focus_gain = true;
        } else {
            runtime.pending_resize = None;
            runtime.focus_gain = false;
            runtime.commit_resize = false;
            runtime.last_sent = None;
            runtime.scroll = ScrollRest::default();
        }
    }

    /// Marks the terminal focused after a host-side placement focus change.
    pub(crate) fn mark_focused(&mut self, target: &TerminalInputTarget) {
        let runtime = self.entries.entry(target.scope.clone()).or_default();
        runtime.placement = target.placement.clone();
        if !runtime.focused {
            runtime.focused = true;
            runtime.focus_gain = true;
        }
    }

    /// Whether the terminal's placement currently holds host focus.
    pub(crate) fn is_focused(&self, scope: &str) -> bool {
        self.entries
            .get(scope)
            .is_some_and(|runtime| runtime.focused)
    }

    /// Records one layout measurement and queues a coalesced resize when needed.
    ///
    /// Measurements for unrendered scopes are ignored so a stale deferred
    /// prepaint callback never resurrects a dropped runtime.
    pub(crate) fn record_measurement(
        &mut self,
        target: &TerminalInputTarget,
        measurement: TerminalMeasurement,
    ) {
        let Some(runtime) = self.entries.get_mut(&target.scope) else {
            return;
        };
        let measured = measurement.measured();
        runtime.geometry = Some(TerminalGeometry::new(measurement, measured));
        if !runtime.focused {
            runtime.pending_resize = None;
            runtime.focus_gain = false;
            runtime.commit_resize = false;
            return;
        }
        if runtime.focus_gain || runtime.commit_resize {
            runtime.pending_resize = Some(measured);
            runtime.focus_gain = false;
            runtime.commit_resize = false;
        } else if runtime.last_sent != Some(measured) {
            runtime.pending_resize = Some(measured);
        }
    }

    /// Takes the latest pending resize, updating the last-emitted cells.
    pub(crate) fn take_pending_resize(&mut self, scope: &str) -> Option<CellCount> {
        let runtime = self.entries.get_mut(scope)?;
        if !runtime.focused {
            return None;
        }
        if (runtime.focus_gain || runtime.commit_resize)
            && let Some(geometry) = runtime.geometry
        {
            runtime.pending_resize = Some(geometry.measured);
            runtime.focus_gain = false;
            runtime.commit_resize = false;
        }
        let pending = runtime.pending_resize.take()?;
        if runtime.last_sent == Some(pending) {
            return None;
        }
        runtime.last_sent = Some(pending);
        Some(pending)
    }

    /// Has the focused terminal send its measured size again when its content
    /// has another one, and says whether it will (WN-29).
    ///
    /// The last size sent proves nothing here: the host withholds the size of
    /// a window that was not the latest active one.
    pub(crate) fn resend_other_size(&mut self) -> bool {
        let mut resends = false;
        for runtime in self.entries.values_mut().filter(|runtime| runtime.focused) {
            let measured = runtime.geometry.map(|geometry| geometry.measured);
            if measured.is_some() && measured != runtime.committed {
                runtime.last_sent = None;
                runtime.commit_resize = true;
                resends = true;
            }
        }
        resends
    }

    /// Records whether the node is a `TerminalView`, and then whether it has
    /// a selection.
    pub(crate) fn set_viewport(&mut self, scope: &str, selection: Option<bool>) {
        if let Some(runtime) = self.entries.get_mut(scope) {
            runtime.selection = selection;
        }
    }

    /// Whether the node is a `TerminalView` (IE-66).
    pub(crate) fn is_viewport(&self, scope: &str) -> bool {
        self.entries
            .get(scope)
            .is_some_and(|runtime| runtime.selection.is_some())
    }

    /// Whether the node has a selection (VT-74).
    pub(crate) fn has_selection(&self, scope: &str) -> bool {
        self.entries
            .get(scope)
            .is_some_and(|runtime| runtime.selection == Some(true))
    }

    /// Adds one scroll event to the terminal's distance and takes its whole
    /// rows or columns as a wheel button and a count.
    pub(crate) fn scrolled(
        &mut self,
        scope: &str,
        event: &ScrollEvent,
        macos: bool,
    ) -> Option<(MouseButton, u32)> {
        let runtime = self.entries.get_mut(scope)?;
        let grid = runtime.geometry.as_ref()?.grid();
        runtime
            .scroll
            .advance(event, grid, macos, self.scroll_speed)
    }

    /// Scrolls every terminal at `speed` from its next delta on (VT-99).
    pub(crate) fn set_scroll_speed(&mut self, speed: ScrollSpeed) {
        self.scroll_speed = speed;
    }

    /// Notes the shown worker; another one clears every scroll rest, because
    /// scopes repeat across workers (VT-89, ID-36).
    pub(crate) fn show_worker(&mut self, worker: Option<&WorkerId>) {
        if self.worker.as_ref() == worker {
            return;
        }
        self.worker = worker.cloned();
        for runtime in self.entries.values_mut() {
            runtime.scroll = ScrollRest::default();
        }
    }

    /// Geometry of one rendered terminal.
    pub(crate) fn geometry(&self, scope: &str) -> Option<&TerminalGeometry> {
        self.entries.get(scope)?.geometry.as_ref()
    }

    /// Whether this scope belongs to a rendered terminal.
    pub(crate) fn contains(&self, scope: &str) -> bool {
        self.entries.contains_key(scope)
    }

    /// Scope of a terminal rendered in `placement` during the current frame.
    ///
    /// Restricting to `seen` skips stale runtimes replaced by a new scope in
    /// the same placement before `retain_seen` drops them.
    pub(crate) fn scope_for_placement(
        &self,
        placement: &str,
        seen: &BTreeSet<String>,
    ) -> Option<&str> {
        self.entries.iter().find_map(|(scope, runtime)| {
            (runtime.placement.as_deref() == Some(placement) && seen.contains(scope))
                .then_some(scope.as_str())
        })
    }

    /// Drops terminal state not rendered in the last frame.
    pub(crate) fn retain_seen(&mut self, seen: &BTreeSet<String>) {
        self.entries.retain(|scope, _| seen.contains(scope));
    }
}

#[cfg(test)]
#[path = "terminal_state_tests.rs"]
mod tests;
