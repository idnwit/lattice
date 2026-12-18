use std::collections::HashMap;

use crate::bounds::{MAX_GRID_COLS_USIZE, MAX_GRID_PATCH_OPS};
use crate::cell::{self, Cell};
use crate::codec::{encoded_len, encoded_op_len};
use crate::error::GridError;
use crate::grid::{Grid, blank_row};
use crate::ops::{EraseOp, GridOp, GridPatch, ScrollOp, WriteOp};
use crate::screen::{Color, Cursor, Snapshot};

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

struct ScrollChoice {
    dir: ScrollDir,
    top: usize,
    bottom: usize,
    n: usize,
    count: usize,
    size: usize,
    interior_ops: HashMap<usize, RowOps>,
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

    fn add_raw(&mut self, count: usize, bytes: usize) {
        self.count += count;
        self.bytes += bytes;
    }

    fn size(&self) -> usize {
        varint_len(self.count) + self.bytes
    }
}

struct BlankCache<'a> {
    new_grid: &'a Grid,
    blank: Vec<Cell>,
    rows: Vec<Option<RowOps>>,
    is_blank: Vec<bool>,
}

impl<'a> BlankCache<'a> {
    fn new(new_grid: &'a Grid) -> Self {
        let is_blank = new_grid
            .cells
            .iter()
            .map(|r| r.iter().all(Cell::is_blank_default))
            .collect();
        Self {
            new_grid,
            blank: blank_row(new_grid.cols),
            rows: (0..new_grid.rows).map(|_| None).collect(),
            is_blank,
        }
    }

    fn get(&mut self, row: usize) -> Result<&RowOps, GridError> {
        if self.rows[row].is_none() {
            let ops = if self.is_blank[row] {
                RowOps::new(Vec::new())
            } else {
                diff_row(row, &self.blank, &self.new_grid.cells[row])?
            };
            self.rows[row] = Some(ops);
        }
        Ok(self.rows[row]
            .as_ref()
            .unwrap_or_else(|| unreachable!("populated above")))
    }

    fn non_blank_rows(&self) -> usize {
        self.is_blank.iter().filter(|&&b| !b).count()
    }

    fn build_reveal_prefix(&mut self, row_ops: &[RowOps]) -> Vec<isize> {
        let mut prefix = Vec::with_capacity(row_ops.len() + 1);
        prefix.push(0);
        let mut acc = 0_isize;
        for (r, r_op) in row_ops.iter().enumerate() {
            let b_bytes = self.get(r).map_or(0, |b| b.bytes);
            acc += r_op.bytes as isize - b_bytes as isize;
            prefix.push(acc);
        }
        prefix
    }
}

enum Chosen {
    Rows,
    Clear,
    Scroll(ScrollChoice),
}

/// Produces the canonical patch transforming `old` into `new`, or `None`
/// when the screens are equal.
///
/// Geometry changes use a sole `replace`. Otherwise, for equal sizes, the
/// result is the smallest of:
/// - row-local `write`/`erase` ops (with exact-cost span coalescing),
/// - `clear` followed by non-blank row writes, or
/// - a vertical `scroll_up`/`scroll_down` (supporting interior edits) plus
///   exterior and revealed row ops,
///   emitted only when its canonical encoding is strictly smaller than the
///   equivalent `replace`.
pub fn diff_snapshots(old: &Snapshot, new: &Snapshot) -> Option<GridPatch> {
    if old == new {
        return None;
    }
    if old.size() != new.size() {
        return Some(replace_patch(new));
    }
    // GridPatch([GridOp::Replace(new)]) = varint(1) [1B] + variant(6) [1B] + encoded(new)
    let replace_len = 2 + encoded_len(new);
    let Ok(old_grid) = Grid::from_snapshot(old) else {
        return Some(replace_patch(new));
    };
    let Ok(new_grid) = Grid::from_snapshot(new) else {
        return Some(replace_patch(new));
    };
    let Ok(row_ops) = build_row_ops(&old_grid, &new_grid) else {
        return Some(replace_patch(new));
    };
    let cursor_op = cursor_op(old.cursor(), new.cursor());
    let row_totals = row_totals(&row_ops, cursor_op.as_ref());
    let mut blank_cache = BlankCache::new(&new_grid);
    let clear_totals =
        eval_clear_gated(&new_grid, &mut blank_cache, &row_totals, cursor_op.as_ref());
    let scroll = find_scroll(
        &old_grid,
        &new_grid,
        &row_ops,
        &mut blank_cache,
        cursor_op.as_ref(),
    );
    let (chosen, best_len) = pick_best(&row_totals, clear_totals.as_ref(), scroll);
    if best_len >= replace_len {
        return Some(replace_patch(new));
    }
    let ops = materialize_ops(chosen, &row_ops, &mut blank_cache, cursor_op.as_ref())?;
    if let Ok(candidate) = GridPatch::try_new(ops)
        && encoded_len(&candidate) < replace_len
    {
        return Some(candidate);
    }
    Some(replace_patch(new))
}

fn materialize_ops(
    chosen: Chosen,
    row_ops: &[RowOps],
    blank_cache: &mut BlankCache<'_>,
    cursor_op: Option<&GridOp>,
) -> Option<Vec<GridOp>> {
    match chosen {
        Chosen::Rows => Some(build_row_patch_ops(row_ops, cursor_op)),
        Chosen::Clear => Some(build_clear_ops(blank_cache, cursor_op)),
        Chosen::Scroll(choice) => build_scroll_ops(&choice, row_ops, blank_cache, cursor_op).ok(),
    }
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

fn cursor_op(old: Cursor, new: Cursor) -> Option<GridOp> {
    (old != new).then_some(GridOp::SetCursor(new))
}

fn build_row_ops(old: &Grid, new: &Grid) -> Result<Vec<RowOps>, GridError> {
    (0..old.rows)
        .map(|row| diff_row(row, &old.cells[row], &new.cells[row]))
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

fn eval_clear_gated(
    new_grid: &Grid,
    blank_cache: &mut BlankCache<'_>,
    row_totals: &Totals,
    cursor: Option<&GridOp>,
) -> Option<Totals> {
    if row_totals.bytes <= 1 || (new_grid.rows == 1 && !blank_cache.is_blank[0]) {
        return None;
    }
    let row_limit = if row_totals.count <= MAX_GRID_PATCH_OPS {
        row_totals.size()
    } else {
        usize::MAX
    };
    let cursor_count = usize::from(cursor.is_some());
    let cursor_bytes = cursor.map_or(0, encoded_op_len);
    let nb = blank_cache.non_blank_rows();
    // Each non-blank row requires at least one WriteOp (min 10 B).
    let lower_bound = varint_len(1 + nb + cursor_count) + 1 + nb * 10 + cursor_bytes;
    if lower_bound >= row_limit {
        return None;
    }
    let mut totals = Totals::new();
    totals.add_raw(1, 1);
    for row in 0..new_grid.rows {
        let r_op = blank_cache.get(row).ok()?;
        totals.add_row(r_op);
        if totals.size() >= row_limit || totals.count > MAX_GRID_PATCH_OPS {
            return None;
        }
    }
    if let Some(op) = cursor {
        totals.add_op(op);
    }
    (totals.count <= MAX_GRID_PATCH_OPS && totals.size() < row_limit).then_some(totals)
}

fn pick_best(
    row_totals: &Totals,
    clear_totals: Option<&Totals>,
    scroll: Option<ScrollChoice>,
) -> (Chosen, usize) {
    let mut best_len = if row_totals.count <= MAX_GRID_PATCH_OPS {
        row_totals.size()
    } else {
        usize::MAX
    };
    let mut chosen = Chosen::Rows;

    if let Some(clear) = clear_totals {
        let size = clear.size();
        if size < best_len {
            best_len = size;
            chosen = Chosen::Clear;
        }
    }

    if let Some(choice) = scroll
        && choice.count <= MAX_GRID_PATCH_OPS
        && choice.size < best_len
    {
        best_len = choice.size;
        chosen = Chosen::Scroll(choice);
    }

    (chosen, best_len)
}

fn build_row_patch_ops(row_ops: &[RowOps], cursor: Option<&GridOp>) -> Vec<GridOp> {
    let mut ops = Vec::new();
    for row in row_ops {
        ops.extend(row.ops.iter().cloned());
    }
    if let Some(op) = cursor {
        ops.push(op.clone());
    }
    ops
}

fn build_clear_ops(blank_cache: &BlankCache<'_>, cursor: Option<&GridOp>) -> Vec<GridOp> {
    let mut ops = vec![GridOp::Clear];
    for row in blank_cache.rows.iter().flatten() {
        ops.extend(row.ops.iter().cloned());
    }
    if let Some(op) = cursor {
        ops.push(op.clone());
    }
    ops
}

fn diff_row(row: usize, old: &[Cell], new: &[Cell]) -> Result<RowOps, GridError> {
    if old == new {
        return Ok(RowOps::new(Vec::new()));
    }
    let cols = old.len();
    let mut changed_buf = [false; MAX_GRID_COLS_USIZE];
    let changed = &mut changed_buf[..cols];
    for (flag, (left, right)) in changed.iter_mut().zip(old.iter().zip(new.iter())) {
        *flag = left != right;
    }
    expand_wide(changed, old);
    expand_wide(changed, new);

    let row_u32 = u32::try_from(row).map_err(|_| GridError::OpOutOfRange)?;
    let spans = collect_changed_spans(changed);
    if spans.is_empty() {
        return Ok(RowOps::new(Vec::new()));
    }
    if spans.len() == 1 {
        let (start, end) = spans[0];
        return Ok(RowOps::new(vec![span_op(
            row_u32,
            start,
            &new[start..end],
        )?]));
    }
    coalesce_spans(row_u32, &spans, new)
}

fn collect_changed_spans(changed: &[bool]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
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
        spans.push((start, col));
    }
    spans
}

fn coalesce_spans(
    row_u32: u32,
    spans: &[(usize, usize)],
    new: &[Cell],
) -> Result<RowOps, GridError> {
    let k = spans.len();
    let mut dp_bytes = vec![usize::MAX; k];
    let mut dp_ops = vec![usize::MAX; k];
    let mut dp_prev = vec![0_usize; k];

    for i in 0..k {
        let (best_b, best_o, best_j) = dp_step(row_u32, i, spans, new, &dp_bytes, &dp_ops);
        dp_bytes[i] = best_b;
        dp_ops[i] = best_o;
        dp_prev[i] = best_j;
    }

    let intervals = reconstruct_intervals(spans, &dp_prev);
    let mut ops = Vec::with_capacity(intervals.len());
    for (start, end) in intervals {
        ops.push(span_op(row_u32, start, &new[start..end])?);
    }
    Ok(RowOps::new(ops))
}

fn dp_step(
    row_u32: u32,
    i: usize,
    spans: &[(usize, usize)],
    new: &[Cell],
    dp_bytes: &[usize],
    dp_ops: &[usize],
) -> (usize, usize, usize) {
    let end = spans[i].1;
    let mut best_b = usize::MAX;
    let mut best_o = usize::MAX;
    let mut best_j = i;
    let mut non_blank_gap_bytes = 0_usize;
    let mut j = i;
    loop {
        let start = spans[j].0;
        let cost = span_cost(row_u32, start, &new[start..end]);
        let prev_b = if j == 0 { 0 } else { dp_bytes[j - 1] };
        let prev_o = if j == 0 { 0 } else { dp_ops[j - 1] };
        let cand_b = prev_b.saturating_add(cost);
        let cand_o = prev_o + 1;
        if cand_b < best_b || (cand_b == best_b && cand_o < best_o) {
            best_b = cand_b;
            best_o = cand_o;
            best_j = j;
        }
        if j == 0 {
            break;
        }
        non_blank_gap_bytes += gap_non_blank_bytes(&new[spans[j - 1].1..spans[j].0]);
        if non_blank_gap_bytes > 18 {
            break;
        }
        j -= 1;
    }
    (best_b, best_o, best_j)
}

fn gap_non_blank_bytes(gap: &[Cell]) -> usize {
    gap.iter()
        .filter(|cell| !cell.is_blank_default())
        .map(Cell::text_len)
        .sum()
}

fn reconstruct_intervals(spans: &[(usize, usize)], dp_prev: &[usize]) -> Vec<(usize, usize)> {
    let mut intervals = Vec::new();
    let mut idx = spans.len();
    while idx > 0 {
        let j = dp_prev[idx - 1];
        intervals.push((spans[j].0, spans[idx - 1].1));
        idx = j;
    }
    intervals.reverse();
    intervals
}

fn color_cost(color: Color) -> usize {
    match color {
        Color::Default => 1,
        Color::Palette(_) => 2,
        Color::Rgb { .. } => 4,
    }
}

fn run_cost(bytes: usize, fg: Color, bg: Color) -> usize {
    varint_len(bytes) + bytes + color_cost(fg) + color_cost(bg) + 1
}

/// Exact postcard byte length of `span_op(row, start, cells)` without heap allocation.
fn span_cost(row: u32, start: usize, cells: &[Cell]) -> usize {
    let len = cells.len();
    if cells.iter().all(Cell::is_blank_default) {
        return 1 + varint_len(row as usize) + varint_len(start) + varint_len(len);
    }
    let mut run_count = 0_usize;
    let mut runs_bytes = 0_usize;
    let mut cur_style: Option<(Color, Color, u8)> = None;
    let mut cur_bytes = 0_usize;

    for cell in cells {
        if cell.is_continuation() {
            continue;
        }
        let text_len = cell.text_len();
        let style = (cell.fg, cell.bg, cell.attrs);
        match cur_style {
            Some(prev) if prev == style => cur_bytes += text_len,
            Some((fg, bg, _)) => {
                runs_bytes += run_cost(cur_bytes, fg, bg);
                run_count += 1;
                cur_style = Some(style);
                cur_bytes = text_len;
            }
            None => {
                cur_style = Some(style);
                cur_bytes = text_len;
            }
        }
    }
    if let Some((fg, bg, _)) = cur_style {
        runs_bytes += run_cost(cur_bytes, fg, bg);
        run_count += 1;
    }

    1 + varint_len(row as usize)
        + varint_len(start)
        + varint_len(len)
        + varint_len(run_count)
        + runs_bytes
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

fn mix_byte(h: &mut u64, byte: u8) {
    *h ^= u64::from(byte);
    *h = h.wrapping_mul(0x0100_0000_01b3);
}

fn mix_color(h: &mut u64, color: Color) {
    match color {
        Color::Default => mix_byte(h, 0),
        Color::Palette(idx) => {
            mix_byte(h, 1);
            mix_byte(h, idx);
        }
        Color::Rgb { r, g, b } => {
            mix_byte(h, 2);
            mix_byte(h, r);
            mix_byte(h, g);
            mix_byte(h, b);
        }
    }
}

fn hash_row(cells: &[Cell]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for cell in cells {
        match cell.text() {
            Some((text, width)) => {
                mix_byte(&mut h, width);
                for &b in text.as_bytes() {
                    mix_byte(&mut h, b);
                }
            }
            None => mix_byte(&mut h, 0),
        }
        mix_color(&mut h, cell.fg);
        mix_color(&mut h, cell.bg);
        mix_byte(&mut h, cell.attrs);
    }
    h
}

struct ScrollCtx<'a> {
    old: &'a Grid,
    new: &'a Grid,
    old_hashes: Vec<u64>,
    new_hashes: Vec<u64>,
    rows: &'a [RowOps],
    reveal_prefix: Option<Vec<isize>>,
}

impl<'a> ScrollCtx<'a> {
    fn rows_match(&self, old_row: usize, new_row: usize) -> bool {
        self.old_hashes[old_row] == self.new_hashes[new_row]
            && self.old.cells[old_row] == self.new.cells[new_row]
    }

    fn ensure_reveal_prefix(&mut self, blank_cache: &mut BlankCache<'_>) {
        if self.reveal_prefix.is_none() {
            self.reveal_prefix = Some(blank_cache.build_reveal_prefix(self.rows));
        }
    }
}

fn find_scroll(
    old: &Grid,
    new: &Grid,
    rows: &[RowOps],
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
) -> Option<ScrollChoice> {
    let mut ctx = ScrollCtx {
        old,
        new,
        old_hashes: old.cells.iter().map(|r| hash_row(r)).collect(),
        new_hashes: new.cells.iter().map(|r| hash_row(r)).collect(),
        rows,
        reveal_prefix: None,
    };
    let mut best = None;
    for n in 1..old.rows {
        scan_dir(&mut ctx, ScrollDir::Up, n, blank_cache, cursor, &mut best);
        scan_dir(&mut ctx, ScrollDir::Down, n, blank_cache, cursor, &mut best);
    }
    best
}

fn scan_dir(
    ctx: &mut ScrollCtx<'_>,
    dir: ScrollDir,
    n: usize,
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
    best: &mut Option<ScrollChoice>,
) {
    let (r_start, r_end) = match dir {
        ScrollDir::Up => (0, ctx.old.rows - n),
        ScrollDir::Down => (n, ctx.old.rows),
    };
    let (first_useful, last_useful, has_gap) =
        scan_exact_runs(ctx, dir, n, r_start, r_end, blank_cache, cursor, best);
    if has_gap
        && let Some(first) = first_useful
        && first < last_useful
    {
        scan_noisy_dir(ctx, dir, n, first, last_useful, blank_cache, cursor, best);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal run scanner passes scan bounds and shared scroll context"
)]
fn scan_exact_runs(
    ctx: &ScrollCtx<'_>,
    dir: ScrollDir,
    n: usize,
    r_start: usize,
    r_end: usize,
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
    best: &mut Option<ScrollChoice>,
) -> (Option<usize>, usize, bool) {
    let mut r = r_start;
    let mut first_useful = None;
    let mut last_useful = 0_usize;
    let mut has_gap = false;

    while r < r_end {
        if !ctx.rows_match(src_row(dir, r, n), r) {
            has_gap |= first_useful.is_some();
            r += 1;
            continue;
        }
        let start = r;
        while r < r_end && ctx.rows_match(src_row(dir, r, n), r) {
            if ctx.rows[r].bytes > 0 {
                first_useful.get_or_insert(r);
                last_useful = r;
            }
            r += 1;
        }
        let (top, bottom) = match dir {
            ScrollDir::Up => (start, r - 1 + n),
            ScrollDir::Down => (start - n, r - 1),
        };
        consider_scroll(
            dir,
            top,
            bottom,
            n,
            ctx.rows,
            blank_cache,
            cursor,
            HashMap::new(),
            best,
        );
    }
    (first_useful, last_useful, has_gap)
}

fn src_row(dir: ScrollDir, dst: usize, n: usize) -> usize {
    match dir {
        ScrollDir::Up => dst + n,
        ScrollDir::Down => dst - n,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "noisy scroll Kadane scan shares context, shift bounds, and output choice"
)]
fn scan_noisy_dir(
    ctx: &mut ScrollCtx<'_>,
    dir: ScrollDir,
    n: usize,
    first: usize,
    last: usize,
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
    best: &mut Option<ScrollChoice>,
) {
    let mut interior = compute_interior_diffs(ctx, dir, n, first, last);
    ctx.ensure_reveal_prefix(blank_cache);
    let prefix = ctx.reveal_prefix.as_deref().unwrap_or(&[]);
    let best_range = match dir {
        ScrollDir::Up => kadane_up(first, last, n, ctx.rows, &interior, prefix),
        ScrollDir::Down => kadane_down(first, last, n, ctx.rows, &interior, prefix),
    };
    if let Some((top, bottom)) = best_range {
        let (in_lo, in_hi) = match dir {
            ScrollDir::Up => (top, bottom - n),
            ScrollDir::Down => (top + n, bottom),
        };
        interior.retain(|&r, _| r >= in_lo && r <= in_hi);
        consider_scroll(
            dir,
            top,
            bottom,
            n,
            ctx.rows,
            blank_cache,
            cursor,
            interior,
            best,
        );
    }
}

fn compute_interior_diffs(
    ctx: &ScrollCtx<'_>,
    dir: ScrollDir,
    n: usize,
    first: usize,
    last: usize,
) -> HashMap<usize, RowOps> {
    let mut interior = HashMap::new();
    for r in first..=last {
        let src = src_row(dir, r, n);
        if !ctx.rows_match(src, r)
            && let Ok(ops) = diff_row(r, &ctx.old.cells[src], &ctx.new.cells[r])
        {
            interior.insert(r, ops);
        }
    }
    interior
}

fn kadane_up(
    first: usize,
    last: usize,
    n: usize,
    rows: &[RowOps],
    interior: &HashMap<usize, RowOps>,
    reveal_prefix: &[isize],
) -> Option<(usize, usize)> {
    let mut best_gain = 0_isize;
    let mut best_range = None;
    let mut cur_gain = 0_isize;
    let mut cur_top = first;
    for r in first..=last {
        let shift_cost = interior.get(&r).map_or(0, |o| o.bytes) as isize;
        let step_gain = rows[r].bytes as isize - shift_cost;
        if cur_gain <= 0 {
            cur_gain = step_gain;
            cur_top = r;
        } else {
            cur_gain += step_gain;
        }
        let reveal_gain = reveal_prefix[r + n + 1] - reveal_prefix[r + 1];
        if cur_gain + reveal_gain > best_gain {
            best_gain = cur_gain + reveal_gain;
            best_range = Some((cur_top, r + n));
        }
    }
    best_range
}

fn kadane_down(
    first: usize,
    last: usize,
    n: usize,
    rows: &[RowOps],
    interior: &HashMap<usize, RowOps>,
    reveal_prefix: &[isize],
) -> Option<(usize, usize)> {
    let mut best_gain = 0_isize;
    let mut best_range = None;
    let mut cur_gain = 0_isize;
    let mut cur_bottom = last;
    for r in (first..=last).rev() {
        let shift_cost = interior.get(&r).map_or(0, |o| o.bytes) as isize;
        let step_gain = rows[r].bytes as isize - shift_cost;
        if cur_gain <= 0 {
            cur_gain = step_gain;
            cur_bottom = r;
        } else {
            cur_gain += step_gain;
        }
        let top = r - n;
        let reveal_gain = reveal_prefix[r] - reveal_prefix[top];
        if cur_gain + reveal_gain > best_gain {
            best_gain = cur_gain + reveal_gain;
            best_range = Some((top, cur_bottom));
        }
    }
    best_range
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
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
    interior_ops: HashMap<usize, RowOps>,
    best: &mut Option<ScrollChoice>,
) {
    let Ok(scroll) = scroll_op(dir, top, bottom, n) else {
        return;
    };
    let mut totals = Totals::new();
    totals.add_op(&scroll);
    if let Some(op) = cursor {
        totals.add_op(op);
    }
    for (row, ops) in rows.iter().enumerate() {
        if row < top || row > bottom {
            totals.add_row(ops);
        } else if revealed(dir, top, bottom, n, row) {
            let Ok(b_ops) = blank_cache.get(row) else {
                return;
            };
            totals.add_row(b_ops);
        } else if let Some(i_ops) = interior_ops.get(&row) {
            totals.add_row(i_ops);
        }
    }
    if totals.count > MAX_GRID_PATCH_OPS {
        return;
    }
    let size = totals.size();
    if best.as_ref().is_none_or(|current| size < current.size) {
        *best = Some(ScrollChoice {
            dir,
            top,
            bottom,
            n,
            count: totals.count,
            size,
            interior_ops,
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

fn build_scroll_ops(
    choice: &ScrollChoice,
    row_ops: &[RowOps],
    blank_cache: &mut BlankCache<'_>,
    cursor: Option<&GridOp>,
) -> Result<Vec<GridOp>, GridError> {
    let scroll = scroll_op(choice.dir, choice.top, choice.bottom, choice.n)?;
    let mut ops = vec![scroll];
    for (row, r_ops) in row_ops.iter().enumerate() {
        if row < choice.top || row > choice.bottom {
            ops.extend(r_ops.ops.iter().cloned());
        } else if revealed(choice.dir, choice.top, choice.bottom, choice.n, row) {
            ops.extend(blank_cache.get(row)?.ops.iter().cloned());
        } else if let Some(i_ops) = choice.interior_ops.get(&row) {
            ops.extend(i_ops.ops.iter().cloned());
        }
    }
    if let Some(op) = cursor {
        ops.push(op.clone());
    }
    Ok(ops)
}
