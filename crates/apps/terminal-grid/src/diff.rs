use crate::bounds::MAX_GRID_PATCH_OPS;
use crate::cell::{self, Cell};
use crate::codec::{encode_patch, encoded_op_len};
use crate::error::GridError;
use crate::grid::{Grid, blank_row};
use crate::ops::{EraseOp, GridOp, GridPatch, ScrollOp, WriteOp};
use crate::screen::Snapshot;

/// Row-local ops with their encoded contribution to a patch.
struct RowOps {
    ops: Vec<GridOp>,
    count: usize,
    bytes: usize,
}

impl RowOps {
    fn new(ops: Vec<GridOp>) -> Self {
        let bytes = ops.iter().map(encoded_op_len).sum();
        Self {
            count: ops.len(),
            bytes,
            ops,
        }
    }
}

#[derive(Clone, Copy)]
enum ScrollDir {
    Up,
    Down,
}

#[derive(Clone, Copy)]
struct ScrollChoice {
    dir: ScrollDir,
    top: usize,
    bottom: usize,
    n: usize,
    count: usize,
    size: usize,
}

struct Totals {
    count: usize,
    bytes: usize,
}

impl Totals {
    fn new() -> Self {
        Self { count: 0, bytes: 0 }
    }

    fn add_row(&mut self, row: &RowOps) {
        self.count += row.count;
        self.bytes += row.bytes;
    }

    fn add_op(&mut self, op: &GridOp) {
        self.count += 1;
        self.bytes += encoded_op_len(op);
    }

    fn size(&self) -> usize {
        varint_len(self.count) + self.bytes
    }
}

/// Produces the canonical patch transforming `old` into `new`, or `None`
/// when the screens are equal.
///
/// Geometry changes use a sole `replace`. Otherwise, for equal sizes, the
/// result is the smaller of an exact vertical scroll patch and a row-write
/// patch, emitted only when its canonical encoding is strictly smaller than
/// the equivalent `replace`; otherwise the result is `replace`. A scroll op
/// is chosen only when its complete patch is strictly smaller than the
/// row-write patch.
pub fn diff_snapshots(old: &Snapshot, new: &Snapshot) -> Option<GridPatch> {
    if old == new {
        return None;
    }
    let replace = replace_patch(new);
    if old.size() != new.size() {
        return Some(replace);
    }
    let replace_len = encode_patch(&replace).len();
    let old_grid = match Grid::from_snapshot(old) {
        Ok(grid) => grid,
        Err(_) => return Some(replace),
    };
    let new_grid = match Grid::from_snapshot(new) {
        Ok(grid) => grid,
        Err(_) => return Some(replace),
    };
    let row_ops = match build_row_ops(&old_grid, &new_grid) {
        Ok(ops) => ops,
        Err(_) => return Some(replace),
    };
    let blank_ops = match build_blank_ops(&new_grid) {
        Ok(ops) => ops,
        Err(_) => return Some(replace),
    };
    let cursor_op = cursor_op(old.cursor(), new.cursor());
    let row_totals = row_totals(&row_ops, cursor_op.as_ref());
    let scroll = find_scroll(
        &old_grid,
        &new_grid,
        &row_ops,
        &blank_ops,
        cursor_op.as_ref(),
    );
    let chosen = choose_candidate(
        &row_ops,
        &blank_ops,
        cursor_op.as_ref(),
        &row_totals,
        scroll,
    );
    if let Some((ops, len)) = chosen
        && len < replace_len
        && let Ok(candidate) = GridPatch::try_new(ops)
        && encode_patch(&candidate).len() < replace_len
    {
        return Some(candidate);
    }
    Some(replace)
}

#[expect(
    clippy::expect_used,
    reason = "a validated snapshot's sole replace patch always fits the spec's op and byte bounds (GSE-6)"
)]
fn replace_patch(new: &Snapshot) -> GridPatch {
    GridPatch::try_new(vec![GridOp::Replace(new.clone())]).expect("replace patch fits spec bounds")
}

fn varint_len(value: usize) -> usize {
    let mut bytes = 1;
    let mut rest = value >> 7;
    while rest != 0 {
        bytes += 1;
        rest >>= 7;
    }
    bytes
}

fn cursor_op(old: crate::screen::Cursor, new: crate::screen::Cursor) -> Option<GridOp> {
    (old != new).then_some(GridOp::SetCursor(new))
}

fn build_row_ops(old: &Grid, new: &Grid) -> Result<Vec<RowOps>, GridError> {
    (0..old.rows)
        .map(|row| diff_row(row, &old.cells[row], &new.cells[row]))
        .collect()
}

fn build_blank_ops(new: &Grid) -> Result<Vec<RowOps>, GridError> {
    let blank = blank_row(new.cols);
    (0..new.rows)
        .map(|row| diff_row(row, &blank, &new.cells[row]))
        .collect()
}

fn row_totals(rows: &[RowOps], cursor: Option<&GridOp>) -> Totals {
    let mut totals = Totals::new();
    for row in rows {
        totals.add_row(row);
    }
    if let Some(op) = cursor {
        totals.add_op(op);
    }
    totals
}

fn diff_row(row: usize, old: &[Cell], new: &[Cell]) -> Result<RowOps, GridError> {
    if old == new {
        return Ok(RowOps::new(Vec::new()));
    }
    let mut changed: Vec<bool> = old
        .iter()
        .zip(new.iter())
        .map(|(left, right)| left != right)
        .collect();
    expand_wide(&mut changed, old);
    expand_wide(&mut changed, new);
    let row = u32::try_from(row).map_err(|_| GridError::OpOutOfRange)?;
    let mut ops = Vec::new();
    let mut col = 0;
    while col < changed.len() {
        if !changed[col] {
            col += 1;
            continue;
        }
        let start = col;
        while col < changed.len() && changed[col] {
            col += 1;
        }
        ops.push(span_op(row, start, &new[start..col])?);
    }
    Ok(RowOps::new(ops))
}

/// Expands changed cells to cover both halves of any wide glyph in `row`.
fn expand_wide(changed: &mut [bool], row: &[Cell]) {
    for (col, cell) in row.iter().enumerate() {
        if cell.is_wide_lead() && col + 1 < changed.len() && (changed[col] || changed[col + 1]) {
            changed[col] = true;
            changed[col + 1] = true;
        }
    }
}

fn span_op(row: u32, start: usize, cells: &[Cell]) -> Result<GridOp, GridError> {
    let col = u32::try_from(start).map_err(|_| GridError::OpOutOfRange)?;
    let len = u32::try_from(cells.len()).map_err(|_| GridError::OpOutOfRange)?;
    if cells.iter().all(Cell::is_blank_default) {
        return Ok(GridOp::Erase(EraseOp::try_new(row, col, len)?));
    }
    let runs = cell::build_runs(cells, false)?;
    Ok(GridOp::Write(WriteOp::try_new(row, col, len, runs)?))
}

fn find_scroll(
    old: &Grid,
    new: &Grid,
    rows: &[RowOps],
    blank: &[RowOps],
    cursor: Option<&GridOp>,
) -> Option<ScrollChoice> {
    let mut best = None;
    for n in 1..old.rows {
        scan_up(old, new, rows, blank, cursor, n, &mut best);
        scan_down(old, new, rows, blank, cursor, n, &mut best);
    }
    best
}
fn scan_up(
    old: &Grid,
    new: &Grid,
    rows: &[RowOps],
    blank: &[RowOps],
    cursor: Option<&GridOp>,
    n: usize,
    best: &mut Option<ScrollChoice>,
) {
    let limit = old.rows - n;
    let mut r = 0;
    while r < limit {
        if old.cells[r + n] != new.cells[r] {
            r += 1;
            continue;
        }
        let start = r;
        while r < limit && old.cells[r + n] == new.cells[r] {
            r += 1;
        }
        let top = start;
        let bottom = r - 1 + n;
        consider_scroll(ScrollDir::Up, top, bottom, n, rows, blank, cursor, best);
    }
}

fn scan_down(
    old: &Grid,
    new: &Grid,
    rows: &[RowOps],
    blank: &[RowOps],
    cursor: Option<&GridOp>,
    n: usize,
    best: &mut Option<ScrollChoice>,
) {
    let mut r = n;
    while r < old.rows {
        if old.cells[r - n] != new.cells[r] {
            r += 1;
            continue;
        }
        let start = r;
        while r < old.rows && old.cells[r - n] == new.cells[r] {
            r += 1;
        }
        let top = start - n;
        let bottom = r - 1;
        consider_scroll(ScrollDir::Down, top, bottom, n, rows, blank, cursor, best);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal scroll scan carries shared candidate context plus its region"
)]
fn consider_scroll(
    dir: ScrollDir,
    top: usize,
    bottom: usize,
    n: usize,
    rows: &[RowOps],
    blank: &[RowOps],
    cursor: Option<&GridOp>,
    best: &mut Option<ScrollChoice>,
) {
    let scroll = match scroll_op(dir, top, bottom, n) {
        Ok(op) => op,
        Err(_) => return,
    };
    let mut totals = Totals::new();
    totals.add_op(&scroll);
    if let Some(op) = cursor {
        totals.add_op(op);
    }
    for (row, ops) in rows.iter().enumerate() {
        if row < top || row > bottom {
            totals.add_row(ops);
        }
    }
    for (row, ops) in blank.iter().enumerate() {
        if revealed(dir, top, bottom, n, row) {
            totals.add_row(ops);
        }
    }
    if totals.count > MAX_GRID_PATCH_OPS {
        return;
    }
    let size = totals.size();
    if best.is_none_or(|current| size < current.size) {
        *best = Some(ScrollChoice {
            dir,
            top,
            bottom,
            n,
            count: totals.count,
            size,
        });
    }
}
fn revealed(dir: ScrollDir, top: usize, bottom: usize, n: usize, row: usize) -> bool {
    match dir {
        ScrollDir::Up => row > bottom - n && row <= bottom,
        ScrollDir::Down => row >= top && row < top + n,
    }
}

fn scroll_op(dir: ScrollDir, top: usize, bottom: usize, n: usize) -> Result<GridOp, GridError> {
    let top = u32::try_from(top).map_err(|_| GridError::OpOutOfRange)?;
    let bottom = u32::try_from(bottom).map_err(|_| GridError::OpOutOfRange)?;
    let n = u32::try_from(n).map_err(|_| GridError::InvalidOp)?;
    let scroll = ScrollOp::try_new(top, bottom, n)?;
    Ok(match dir {
        ScrollDir::Up => GridOp::ScrollUp(scroll),
        ScrollDir::Down => GridOp::ScrollDown(scroll),
    })
}
fn choose_candidate(
    row_ops: &[RowOps],
    blank_ops: &[RowOps],
    cursor: Option<&GridOp>,
    row_totals: &Totals,
    scroll: Option<ScrollChoice>,
) -> Option<(Vec<GridOp>, usize)> {
    let row_size = row_totals.size();
    if let Some(choice) = scroll
        && choice.size < row_size
        && choice.count <= MAX_GRID_PATCH_OPS
        && let Some(ops) = build_scroll_ops(&choice, row_ops, blank_ops, cursor)
    {
        return Some((ops, choice.size));
    }
    if row_totals.count > MAX_GRID_PATCH_OPS {
        return None;
    }
    let mut ops = Vec::new();
    for row in row_ops {
        ops.extend(row.ops.iter().cloned());
    }
    if let Some(op) = cursor {
        ops.push(op.clone());
    }
    Some((ops, row_size))
}

fn build_scroll_ops(
    choice: &ScrollChoice,
    row_ops: &[RowOps],
    blank_ops: &[RowOps],
    cursor: Option<&GridOp>,
) -> Option<Vec<GridOp>> {
    let scroll = scroll_op(choice.dir, choice.top, choice.bottom, choice.n).ok()?;
    let mut ops = vec![scroll];
    for row in 0..row_ops.len() {
        if row < choice.top || row > choice.bottom {
            ops.extend(row_ops[row].ops.iter().cloned());
        } else if revealed(choice.dir, choice.top, choice.bottom, choice.n, row) {
            ops.extend(blank_ops[row].ops.iter().cloned());
        }
    }
    if let Some(op) = cursor {
        ops.push(op.clone());
    }
    Some(ops)
}
