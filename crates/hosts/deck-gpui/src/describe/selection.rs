//! Pure description of what `TerminalView` adds to a terminal: the selection
//! fill, readable selected text, and the new-rows count (VT-67, VT-68, VT-75,
//! VT-76).

use gpui::Rgba;
use lattice_view_tree::CellRange;

use crate::describe::terminal::{CellDesc, TERMINAL_DIM_ALPHA, TerminalDesc};
use crate::tokens::color;

/// Least text contrast on the selection fill (VT-75, design invariant).
const MIN_CONTRAST: f32 = 4.5;

/// Selected columns of one row, painted as one fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SelectionSpan {
    /// Grid row.
    pub(crate) row: u32,
    /// First selected column.
    pub(crate) col: u32,
    /// Selected column count.
    pub(crate) width: u32,
}

/// The `TerminalView` properties the host draws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewportDesc {
    /// Rows that arrived since the viewer left the live screen.
    pub(crate) new_rows: u32,
    /// Selection fill; empty without a selection.
    pub(crate) selection: Vec<SelectionSpan>,
}

/// Adds the viewport to a described terminal and recolors selected cells.
pub(crate) fn with_viewport(
    mut terminal: TerminalDesc,
    new_rows: u32,
    selection: Option<CellRange>,
) -> TerminalDesc {
    let spans = selection.map_or_else(Vec::new, |range| spans(range, terminal.cols));
    for cell in &mut terminal.cells {
        if spans.iter().any(|span| covers(*span, cell)) {
            select(cell);
        }
    }
    terminal.viewport = Some(ViewportDesc {
        new_rows,
        selection: spans,
    });
    terminal
}

/// One span per selected row; inner rows reach the grid edge (VT-68).
fn spans(range: CellRange, cols: u32) -> Vec<SelectionSpan> {
    (range.start_row..=range.end_row)
        .filter_map(|row| {
            let start = if row == range.start_row {
                range.start_col
            } else {
                0
            };
            let end = if row == range.end_row {
                range.end_col.min(cols)
            } else {
                cols
            };
            let width = end.checked_sub(start).filter(|width| *width > 0)?;
            Some(SelectionSpan {
                row,
                col: start,
                width,
            })
        })
        .collect()
}

fn covers(span: SelectionSpan, cell: &CellDesc) -> bool {
    cell.row == span.row
        && cell.col < span.col.saturating_add(span.width)
        && cell.col.saturating_add(cell.width) > span.col
}

/// Drops the cell background for the fill and keeps the text readable.
fn select(cell: &mut CellDesc) {
    cell.bg = None;
    let alpha = if cell.attrs.dim {
        cell.fg.a * TERMINAL_DIM_ALPHA
    } else {
        cell.fg.a
    };
    let shown = blend(cell.fg, alpha, color::ACCENT_BORDER);
    if contrast(shown, color::ACCENT_BORDER) < MIN_CONTRAST {
        cell.fg = color::FG;
        cell.attrs.dim = false;
    }
}

fn blend(top: Rgba, alpha: f32, under: Rgba) -> Rgba {
    let mix = |over: f32, below: f32| over * alpha + below * (1.0 - alpha);
    Rgba {
        r: mix(top.r, under.r),
        g: mix(top.g, under.g),
        b: mix(top.b, under.b),
        a: 1.0,
    }
}

/// WCAG contrast ratio of two opaque colors.
pub(crate) fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(color: Rgba) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
