use crate::cell::{self, Cell};
use crate::codec::{decode_patch, decode_patch_v2, decode_snapshot, encode_snapshot};
use crate::error::GridError;
use crate::grid::{Grid, blank_row};
use crate::ops::{EraseOp, GridOp, GridPatch, ScrollOp, WriteOp};
use crate::screen::{Cursor, Snapshot};

/// Applies `patch` to `old` atomically and returns the new validated snapshot.
///
/// Ops apply in order on a copy; one invalid op fails the whole patch and
/// leaves `old` untouched. Cell mutations and `clear` never change cursor
/// state. A sole `replace` returns its snapshot unchanged.
///
/// # Errors
///
/// Any out-of-range coordinate, span, region, or cursor, or a failed final
/// canonical validation.
pub fn apply_patch(old: &Snapshot, patch: &GridPatch) -> Result<Snapshot, GridError> {
    let ops = patch.ops();
    if let [GridOp::Replace(snapshot)] = ops {
        return Ok(snapshot.clone());
    }
    let mut grid = Grid::from_snapshot(old)?;
    for op in ops {
        apply_op(&mut grid, op)?;
    }
    grid.to_snapshot()
}

/// Applies canonical snapshot and patch bytes atomically.
///
/// Both payloads are strictly decoded and validated first; the result is the
/// canonical snapshot encoding. The output passes snapshot validation before
/// it is returned.
///
/// # Errors
///
/// Any decode, validation, or apply error.
pub fn apply_patch_bytes(state: &[u8], patch: &[u8]) -> Result<Vec<u8>, GridError> {
    let old = decode_snapshot(state)?;
    let patch = decode_patch(patch)?;
    let new = apply_patch(&old, &patch)?;
    Ok(encode_snapshot(&new))
}

/// Applies canonical snapshot and v2 framed patch bytes atomically.
///
/// # Errors
///
/// Any decode, framing, decompression, validation, or apply error.
pub fn apply_patch_v2_bytes(state: &[u8], patch: &[u8]) -> Result<Vec<u8>, GridError> {
    let old = decode_snapshot(state)?;
    let patch = decode_patch_v2(state, patch)?;
    let new = apply_patch(&old, &patch)?;
    Ok(encode_snapshot(&new))
}

fn apply_op(grid: &mut Grid, op: &GridOp) -> Result<(), GridError> {
    match op {
        GridOp::Write(write) => apply_write(grid, write),
        GridOp::Erase(erase) => apply_erase(grid, erase),
        GridOp::ScrollUp(scroll) => apply_scroll(grid, scroll, true),
        GridOp::ScrollDown(scroll) => apply_scroll(grid, scroll, false),
        GridOp::Clear => {
            clear_cells(grid);
            Ok(())
        }
        GridOp::SetCursor(cursor) => set_cursor(grid, *cursor),
        GridOp::Replace(_) => Err(GridError::ReplaceNotAlone),
    }
}

fn clear_cells(grid: &mut Grid) {
    for row in &mut grid.cells {
        row.fill(Cell::blank());
    }
}

fn set_cursor(grid: &mut Grid, cursor: Cursor) -> Result<(), GridError> {
    let rows = u32::try_from(grid.rows).map_err(|_| GridError::CursorOutOfRange)?;
    let cols = u32::try_from(grid.cols).map_err(|_| GridError::CursorOutOfRange)?;
    if cursor.row() >= rows || cursor.col() >= cols {
        return Err(GridError::CursorOutOfRange);
    }
    grid.cursor = cursor;
    Ok(())
}

fn span_bounds(
    grid: &Grid,
    row: u32,
    col: u32,
    len: u32,
) -> Result<(usize, usize, usize), GridError> {
    if len == 0 {
        return Err(GridError::InvalidOp);
    }
    let row_index = usize::try_from(row).map_err(|_| GridError::OpOutOfRange)?;
    if row_index >= grid.rows {
        return Err(GridError::OpOutOfRange);
    }
    let cols = u32::try_from(grid.cols).map_err(|_| GridError::InvalidSize)?;
    if col >= cols {
        return Err(GridError::OpOutOfRange);
    }
    let end_col = col.checked_add(len).ok_or(GridError::OpOutOfRange)?;
    if end_col > cols {
        return Err(GridError::OpOutOfRange);
    }
    let start = usize::try_from(col).map_err(|_| GridError::OpOutOfRange)?;
    let end = usize::try_from(end_col).map_err(|_| GridError::OpOutOfRange)?;
    Ok((row_index, start, end))
}

/// Blanks any untouched half of a wide glyph split by `[start, end)`.
fn blank_split_wide(cells: &mut [Cell], start: usize, end: usize) {
    if start > 0 && cells[start].is_continuation() {
        cells[start - 1] = Cell::blank();
    }
    if end < cells.len() && cells[end].is_continuation() {
        cells[end] = Cell::blank();
    }
    if cells[start].is_wide_lead() && start + 1 >= end && start + 1 < cells.len() {
        cells[start + 1] = Cell::blank();
    }
}

fn apply_write(grid: &mut Grid, write: &WriteOp) -> Result<(), GridError> {
    let (row_index, start, end) = span_bounds(grid, write.row(), write.col(), write.len())?;
    let new_cells = cell::cells_from_runs(write.runs())?;
    if new_cells.len() != end - start {
        return Err(GridError::RunCoverage);
    }
    let row = grid
        .cells
        .get_mut(row_index)
        .ok_or(GridError::OpOutOfRange)?;
    blank_split_wide(row, start, end);
    for (offset, new_cell) in new_cells.into_iter().enumerate() {
        row[start + offset] = new_cell;
    }
    Ok(())
}

fn apply_erase(grid: &mut Grid, erase: &EraseOp) -> Result<(), GridError> {
    let (row_index, start, end) = span_bounds(grid, erase.row(), erase.col(), erase.len())?;
    let row = grid
        .cells
        .get_mut(row_index)
        .ok_or(GridError::OpOutOfRange)?;
    blank_split_wide(row, start, end);
    for cell in &mut row[start..end] {
        *cell = Cell::blank();
    }
    Ok(())
}

fn apply_scroll(grid: &mut Grid, scroll: &ScrollOp, up: bool) -> Result<(), GridError> {
    if scroll.top() > scroll.bottom() || scroll.n() == 0 {
        return Err(GridError::InvalidOp);
    }
    let top = usize::try_from(scroll.top()).map_err(|_| GridError::OpOutOfRange)?;
    let bottom = usize::try_from(scroll.bottom()).map_err(|_| GridError::OpOutOfRange)?;
    let n = usize::try_from(scroll.n()).map_err(|_| GridError::InvalidOp)?;
    if bottom >= grid.rows {
        return Err(GridError::OpOutOfRange);
    }
    let height = bottom - top + 1;
    if n >= height {
        for row_index in top..=bottom {
            grid.cells[row_index] = blank_row(grid.cols);
        }
        return Ok(());
    }
    let region = grid.cells[top..=bottom].to_vec();
    for offset in 0..height {
        let replacement = if up {
            if offset + n < height {
                region[offset + n].clone()
            } else {
                blank_row(grid.cols)
            }
        } else if offset < n {
            blank_row(grid.cols)
        } else {
            region[offset - n].clone()
        };
        grid.cells[top + offset] = replacement;
    }
    Ok(())
}
