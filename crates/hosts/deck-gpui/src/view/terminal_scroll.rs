//! Scroll distance of one terminal: native scroll deltas to whole rows and
//! columns (VT-83 to VT-94, VT-97 to VT-100).

use std::num::NonZeroU32;

use gpui::{ScrollDelta, ScrollEvent, TouchPhase};
use lattice_input_events::{IE_MAX_PENDING_EVENTS, MouseButton};
use lattice_view_tree::{MAX_TERMINAL_COLS, MAX_TERMINAL_ROWS};

use super::terminal_input::CellGrid;

/// Rows or columns per line of a macOS scroll delta.
const MACOS_LINE_ROWS: f64 = 3.0;

/// Float error allowed when deltas add up to a whole row.
const ROUNDING: f64 = 1e-6;

// VT-94: one scroll event fits the pending events of a viewer.
const _: () = assert!(
    MAX_TERMINAL_ROWS as usize <= IE_MAX_PENDING_EVENTS
        && MAX_TERMINAL_COLS as usize <= IE_MAX_PENDING_EVENTS
);

/// How far a scroll moves, in percent of the device's own distance (VT-97).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollSpeed(NonZeroU32);

impl ScrollSpeed {
    /// The normal speed.
    pub const NORMAL: Self = Self(NonZeroU32::MIN.saturating_add(99));

    /// A speed of `percent`; none for zero, which would never scroll.
    pub fn try_new(percent: u32) -> Option<Self> {
        NonZeroU32::new(percent).map(Self)
    }

    fn factor(self) -> f64 {
        f64::from(self.0.get()) / 100.0
    }
}

impl Default for ScrollSpeed {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Signed fractions of a row and of a column not yet sent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScrollRest {
    rows: f64,
    cols: f64,
}

/// Signed distance of one scroll delta; positive is up or left.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Distance {
    Rows(f64),
    Cols(f64),
}

impl ScrollRest {
    /// Adds one scroll event and takes the whole rows or columns.
    pub(crate) fn advance(
        &mut self,
        event: &ScrollEvent,
        grid: &CellGrid,
        macos: bool,
        speed: ScrollSpeed,
    ) -> Option<(MouseButton, u32)> {
        if event.touch_phase == TouchPhase::Started {
            *self = Self::default();
        }
        let (rest, distance, most, forward, back) = match distance(&event.delta, grid, macos)? {
            Distance::Rows(rows) => (
                &mut self.rows,
                rows,
                grid.rows,
                MouseButton::WheelUp,
                MouseButton::WheelDown,
            ),
            Distance::Cols(cols) => (
                &mut self.cols,
                cols,
                grid.cols,
                MouseButton::WheelLeft,
                MouseButton::WheelRight,
            ),
        };
        let distance = distance * speed.factor();
        // VT-88: a reversal starts over.
        let kept = if *rest * distance < 0.0 { 0.0 } else { *rest };
        let total = (kept + distance).abs();
        let whole = (total + ROUNDING).floor();
        *rest = (total - whole).max(0.0).copysign(distance);
        // VT-93: what is over the bound is lost.
        let count = whole.min(f64::from(most)) as u32;
        let button = if distance > 0.0 { forward } else { back };
        (count > 0).then_some((button, count))
    }
}

/// The distance of `delta` on its larger axis; none for a zero or non-finite
/// delta.
fn distance(delta: &ScrollDelta, grid: &CellGrid, macos: bool) -> Option<Distance> {
    let (dx, dy, cell_w, cell_h) = match delta {
        ScrollDelta::Pixels(delta) => {
            let (cell_w, cell_h) = (f64::from(grid.cell_w), f64::from(grid.cell_h));
            (delta.x.as_f32(), delta.y.as_f32(), cell_w, cell_h)
        }
        ScrollDelta::Lines(delta) => (delta.x, delta.y, 1.0, 1.0),
    };
    if !dx.is_finite() || !dy.is_finite() || (dx == 0.0 && dy == 0.0) {
        return None;
    }
    // A slow notch of a macOS wheel can be a tenth of a line.
    let lines = |lines: f64| match delta {
        ScrollDelta::Lines(_) if macos => lines.signum() * lines.abs().max(1.0) * MACOS_LINE_ROWS,
        _ => lines,
    };
    Some(if dy.abs() >= dx.abs() {
        Distance::Rows(lines(f64::from(dy) / cell_h))
    } else {
        Distance::Cols(lines(f64::from(dx) / cell_w))
    })
}

#[cfg(test)]
#[path = "terminal_scroll_tests.rs"]
mod tests;
