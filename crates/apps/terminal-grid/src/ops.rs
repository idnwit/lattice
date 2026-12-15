use serde::Serialize;

use crate::bounds::{MAX_GRID_COLS, MAX_GRID_PATCH_BYTES, MAX_GRID_PATCH_OPS};
use crate::cell;
use crate::error::GridError;
use crate::screen::{Cursor, Run, Snapshot};

/// `write(row, col, len, runs)` op: overwrites exactly `len` cells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WriteOp {
    row: u32,
    col: u32,
    len: u32,
    runs: Vec<Run>,
}

impl WriteOp {
    /// Constructs a validated write op.
    ///
    /// # Errors
    ///
    /// [`GridError::InvalidOp`] for zero length or a length above
    /// [`MAX_GRID_COLS`], [`GridError::RunStyleSplit`] for adjacent equal-style runs, or
    /// [`GridError::RunCoverage`] when runs do not cover exactly `len` cells.
    pub fn try_new(row: u32, col: u32, len: u32, runs: Vec<Run>) -> Result<Self, GridError> {
        if len == 0 || len > MAX_GRID_COLS {
            return Err(GridError::InvalidOp);
        }
        for pair in runs.windows(2) {
            let (left, right) = (&pair[0], &pair[1]);
            if left.fg() == right.fg() && left.bg() == right.bg() && left.attrs() == right.attrs() {
                return Err(GridError::RunStyleSplit);
            }
        }
        let cells = cell::cells_from_runs(&runs)?;
        let covered = u32::try_from(cells.len()).map_err(|_| GridError::RunCoverage)?;
        if covered != len {
            return Err(GridError::RunCoverage);
        }
        Ok(Self {
            row,
            col,
            len,
            runs,
        })
    }

    /// Target row.
    pub const fn row(&self) -> u32 {
        self.row
    }

    /// Target start column.
    pub const fn col(&self) -> u32 {
        self.col
    }

    /// Span length in cells.
    pub const fn len(&self) -> u32 {
        self.len
    }

    /// Whether the span is empty; always false for a validated op.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Canonical runs covering the span.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }
}

/// `erase(row, col, len)` op: resets `len` cells to blank default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EraseOp {
    row: u32,
    col: u32,
    len: u32,
}

impl EraseOp {
    /// Constructs a validated erase op.
    ///
    /// # Errors
    ///
    /// [`GridError::InvalidOp`] when `len` is zero or above [`MAX_GRID_COLS`].
    pub fn try_new(row: u32, col: u32, len: u32) -> Result<Self, GridError> {
        if len == 0 || len > MAX_GRID_COLS {
            return Err(GridError::InvalidOp);
        }
        Ok(Self { row, col, len })
    }

    /// Target row.
    pub const fn row(&self) -> u32 {
        self.row
    }

    /// Target start column.
    pub const fn col(&self) -> u32 {
        self.col
    }

    /// Span length in cells.
    pub const fn len(&self) -> u32 {
        self.len
    }

    /// Whether the span is empty; always false for a validated op.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Shared payload of `scroll_up` and `scroll_down`: inclusive row region and
/// positive shift count.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScrollOp {
    top: u32,
    bottom: u32,
    n: u32,
}

impl ScrollOp {
    /// Constructs a validated scroll op.
    ///
    /// # Errors
    ///
    /// [`GridError::InvalidOp`] when `top > bottom` or `n == 0`.
    pub fn try_new(top: u32, bottom: u32, n: u32) -> Result<Self, GridError> {
        if top > bottom || n == 0 {
            return Err(GridError::InvalidOp);
        }
        Ok(Self { top, bottom, n })
    }

    /// Inclusive top row.
    pub const fn top(&self) -> u32 {
        self.top
    }

    /// Inclusive bottom row.
    pub const fn bottom(&self) -> u32 {
        self.bottom
    }

    /// Shift count in rows.
    pub const fn n(&self) -> u32 {
        self.n
    }
}

/// One operation of a [`GridPatch`]; variant tags are normative `0..=6`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum GridOp {
    /// Tag 0: overwrite a cell span.
    Write(WriteOp),
    /// Tag 1: reset a cell span to blank default.
    Erase(EraseOp),
    /// Tag 2: scroll a row region up.
    ScrollUp(ScrollOp),
    /// Tag 3: scroll a row region down.
    ScrollDown(ScrollOp),
    /// Tag 4: reset every cell to blank default.
    Clear,
    /// Tag 5: replace cursor state.
    SetCursor(Cursor),
    /// Tag 6: replace size, rows, and cursor atomically.
    Replace(Snapshot),
}

/// Ordered op list applied atomically to one snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GridPatch {
    ops: Vec<GridOp>,
}

impl GridPatch {
    /// Constructs a validated patch.
    ///
    /// # Errors
    ///
    /// [`GridError::EmptyPatch`] for an empty op list,
    /// [`GridError::TooManyOps`] above `MAX_GRID_PATCH_OPS`,
    /// [`GridError::ReplaceNotAlone`] when `replace` is not the sole op, or
    /// [`GridError::Bound`] when the canonical encoding exceeds
    /// `MAX_GRID_PATCH_BYTES`.
    pub fn try_new(ops: Vec<GridOp>) -> Result<Self, GridError> {
        if ops.is_empty() {
            return Err(GridError::EmptyPatch);
        }
        if ops.len() > MAX_GRID_PATCH_OPS {
            return Err(GridError::TooManyOps);
        }
        let has_replace = ops.iter().any(|op| matches!(op, GridOp::Replace(_)));
        if has_replace && ops.len() != 1 {
            return Err(GridError::ReplaceNotAlone);
        }
        let patch = Self { ops };
        if crate::codec::encode_patch(&patch).len() > MAX_GRID_PATCH_BYTES {
            return Err(GridError::Bound {
                what: "patch_bytes",
            });
        }
        Ok(patch)
    }

    /// Ops in application order.
    pub fn ops(&self) -> &[GridOp] {
        &self.ops
    }
}
