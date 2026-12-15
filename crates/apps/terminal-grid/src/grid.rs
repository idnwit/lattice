use crate::cell::{self, Cell};
use crate::error::GridError;
use crate::screen::{Cursor, Row, Size, Snapshot};

/// Expanded mutable cell grid used internally by apply and delta generation.
pub(crate) struct Grid {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) cells: Vec<Vec<Cell>>,
    pub(crate) cursor: Cursor,
}

impl Grid {
    /// Expands one validated snapshot into a rectangular cell grid.
    pub(crate) fn from_snapshot(snapshot: &Snapshot) -> Result<Self, GridError> {
        let cols = usize::try_from(snapshot.size().cols()).map_err(|_| GridError::InvalidSize)?;
        let rows = usize::try_from(snapshot.size().rows()).map_err(|_| GridError::InvalidSize)?;
        if snapshot.rows().len() != rows {
            return Err(GridError::RowCount);
        }
        let mut grid_rows = Vec::with_capacity(rows);
        for row in snapshot.rows() {
            let mut cells = cell::cells_from_runs(row.runs())?;
            if cells.len() > cols {
                return Err(GridError::RowWidth);
            }
            cells.resize(cols, Cell::blank());
            grid_rows.push(cells);
        }
        Ok(Self {
            cols,
            rows,
            cells: grid_rows,
            cursor: snapshot.cursor(),
        })
    }

    /// Re-encodes the grid as one canonical validated snapshot.
    pub(crate) fn to_snapshot(&self) -> Result<Snapshot, GridError> {
        let cols = u32::try_from(self.cols).map_err(|_| GridError::InvalidSize)?;
        let rows = u32::try_from(self.rows).map_err(|_| GridError::InvalidSize)?;
        let size = Size::try_new(cols, rows)?;
        let mut out = Vec::with_capacity(self.rows);
        for cells in &self.cells {
            let runs = cell::build_runs(cells, true)?;
            let row = if runs.is_empty() {
                Row::blank()
            } else {
                Row::try_new(runs)?
            };
            out.push(row);
        }
        Snapshot::try_new(size, out, self.cursor)
    }
}

/// A blank default row of `cols` cells.
pub(crate) fn blank_row(cols: usize) -> Vec<Cell> {
    vec![Cell::blank(); cols]
}
