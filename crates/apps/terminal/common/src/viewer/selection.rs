//! Selection anchored to row identities, cell snapping, and copied text
//! (TV-20, TV-21, TV-23, TV-30).

use std::collections::BTreeMap;

use lattice_terminal_grid::Row;
use lattice_view_tree::{CellRange, cells};

use super::cache::CachedRow;

/// One cell by row identity and column.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Point {
    pub(super) row: u64,
    pub(super) col: u32,
}

/// An anchor and a head, both inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) anchor: Point,
    pub(super) head: Point,
}

impl Selection {
    /// First and last cell in reading order.
    pub(super) fn ordered(self) -> (Point, Point) {
        (self.anchor.min(self.head), self.anchor.max(self.head))
    }
}

/// The logical cells of one row; a continuation cell is `None`.
fn grid(row: &Row) -> Vec<Option<String>> {
    let mut out = Vec::new();
    for run in row.runs() {
        for cell in cells(run.text()).unwrap_or_default() {
            out.push(Some(cell.text().to_owned()));
            if cell.width() == 2 {
                out.push(None);
            }
        }
    }
    out
}

fn is_continuation(cells: &[Option<String>], col: u32) -> bool {
    matches!(cells.get(col as usize), Some(None))
}

/// The first column of the cell covering `col` (TV-21).
pub(super) fn cell_start(row: Option<&Row>, col: u32) -> u32 {
    match row {
        Some(row) if is_continuation(&grid(row), col) => col.saturating_sub(1),
        _ => col,
    }
}

/// The column after the cell covering `col` (TV-21).
fn cell_end(row: Option<&Row>, col: u32) -> u32 {
    let end = col.saturating_add(1);
    match row {
        Some(row) if is_continuation(&grid(row), end) => end.saturating_add(1),
        _ => end,
    }
}

/// The part of `selection` inside the screen of `size` shown from `top`.
pub(super) fn visible<'a>(
    selection: Selection,
    top: u64,
    size: (u32, u32),
    row: impl Fn(u64) -> Option<&'a Row>,
) -> Option<CellRange> {
    let (cols, rows) = size;
    let (start, end) = selection.ordered();
    let bottom = top.saturating_add(u64::from(rows));
    if cols == 0 || end.row < top || start.row >= bottom {
        return None;
    }
    let (start_row, start_col) = if start.row < top {
        (0, 0)
    } else {
        let col = cell_start(row(start.row), start.col).min(cols - 1);
        ((start.row - top) as u32, col)
    };
    let (end_row, end_col) = if end.row >= bottom {
        (rows - 1, cols)
    } else {
        let col = cell_end(row(end.row), end.col).min(cols);
        ((end.row - top) as u32, col)
    };
    Some(CellRange {
        start_row,
        start_col,
        end_row,
        end_col,
    })
}

/// The selected text of row `id`, without its join to the next row.
pub(super) fn row_text(
    selection: Selection,
    id: u64,
    cached: &CachedRow,
    next: Option<&CachedRow>,
    cols: u32,
) -> String {
    let (start, end) = selection.ordered();
    let cells = grid(&cached.row);
    let last = id == end.row;
    let from = if id == start.row {
        cell_start(Some(&cached.row), start.col)
    } else {
        0
    };
    let to = if last {
        cell_end(Some(&cached.row), end.col)
    } else {
        u32::MAX
    };
    let joined = cached.wrapped && !last;
    let width = if joined {
        wrapped_width(cells.len(), next, cols)
    } else {
        cells.len()
    };
    let mut text = String::new();
    for col in (from as usize)..width.min(to as usize) {
        match cells.get(col) {
            Some(Some(cluster)) => text.push_str(cluster),
            Some(None) => {}
            None => text.push(' '),
        }
    }
    if !joined {
        text.truncate(text.trim_end_matches(' ').len());
    }
    text
}

/// Canonical rows lose trailing blanks, so a wrapped row is padded back to the
/// grid width. Before a wide cluster the last column is taken to be the gap
/// left by its early wrap, not text.
fn wrapped_width(len: usize, next: Option<&CachedRow>, cols: u32) -> usize {
    let wide_next = next.is_some_and(|next| is_continuation(&grid(&next.row), 1));
    len.max((cols as usize).saturating_sub(usize::from(wide_next)))
}

/// Each cell of a row by its first column, padded to the grid when the row
/// wraps into `next`.
pub(super) fn clusters(
    cached: &CachedRow,
    next: Option<&CachedRow>,
    cols: u32,
) -> Vec<(u32, String)> {
    let cells = grid(&cached.row);
    let width = if cached.wrapped {
        wrapped_width(cells.len(), next, cols)
    } else {
        cells.len()
    };
    (0..width)
        .filter_map(|col| match cells.get(col) {
            Some(cell) => Some((col as u32, cell.clone()?)),
            None => Some((col as u32, " ".to_owned())),
        })
        .collect()
}

/// The copied text of `selection` from all of its rows (TV-23, TV-30).
pub(super) fn text(selection: Selection, rows: &BTreeMap<u64, CachedRow>, cols: u32) -> String {
    let (start, end) = selection.ordered();
    let mut out = String::new();
    for id in start.row..=end.row {
        let Some(cached) = rows.get(&id) else {
            continue;
        };
        out.push_str(&row_text(selection, id, cached, rows.get(&(id + 1)), cols));
        if id != end.row && !cached.wrapped {
            out.push('\n');
        }
    }
    out
}
