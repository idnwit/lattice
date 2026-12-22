use lattice_terminal_grid::{GridError, Row};

use crate::cell::{Cell, row_from_cells};
use crate::line::Line;
use crate::style::Style;

/// Saved cursor position and style for DECSC / DECRC and mode 1049.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SavedCursor {
    pub(crate) row: usize,
    pub(crate) col: usize,
    pub(crate) style: Style,
}

/// How the cursor reached the row it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placement {
    /// By anything but absolute addressing.
    Relative,
    /// Absolute addressing that stayed on the row, as `vim` repaints a line it
    /// has just wrapped.
    SameRow,
    /// Absolute addressing from another row.
    NewRow,
}

/// One rectangular screen grid with its own cursor, scroll region, and save slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) cells: Vec<Line>,
    pub(crate) cursor_row: usize,
    pub(crate) cursor_col: usize,
    pub(crate) pending_wrap: bool,
    pub(crate) scroll_top: usize,
    pub(crate) scroll_bottom: usize,
    /// How the cursor reached the row it is on (TV-50, TV-51, TV-63).
    pub(crate) placement: Placement,
    /// Set when row `0` lost its start: the newest history row no longer
    /// wraps into it.
    pub(crate) history_unwrapped: bool,
    saved_cursor: Option<SavedCursor>,
}

impl Grid {
    /// Creates a blank grid; both dimensions are clamped to at least one.
    pub(crate) fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        Self {
            cols,
            rows,
            cells: vec![Line::blank(cols, Style::default()); rows],
            cursor_row: 0,
            cursor_col: 0,
            pending_wrap: false,
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
            placement: Placement::Relative,
            history_unwrapped: false,
            saved_cursor: None,
        }
    }

    /// Column count.
    pub(crate) const fn cols(&self) -> usize {
        self.cols
    }

    /// Row count.
    pub(crate) const fn rows(&self) -> usize {
        self.rows
    }

    /// Cursor position as zero-based `(row, col)`.
    pub(crate) const fn cursor(&self) -> (usize, usize) {
        (self.cursor_row, self.cursor_col)
    }

    /// True when the cursor row lies inside the scrolling region.
    pub(crate) const fn in_scroll_region(&self) -> bool {
        self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom
    }

    /// Converts every expanded row to a canonical `Row`.
    pub(crate) fn canonical_rows(&self) -> Result<Vec<Row>, GridError> {
        self.cells.iter().map(|row| row_from_cells(row)).collect()
    }

    /// Clears every cell to a blank cell carrying `style`.
    pub(crate) fn clear_all(&mut self, style: Style) {
        self.lose_row_start(0);
        for row in &mut self.cells {
            row.wrap_width = 0;
            for cell in row.iter_mut() {
                *cell = Cell::blank_with(style);
            }
        }
    }

    /// Moves the cursor to a zero-based cell, clamped to the grid.
    pub(crate) fn set_cursor(&mut self, row: usize, col: usize) {
        self.cursor_row = row.min(self.rows.saturating_sub(1));
        self.cursor_col = col.min(self.cols.saturating_sub(1));
        self.pending_wrap = false;
    }

    /// Moves the cursor to an absolute column.
    pub(crate) fn set_col(&mut self, col: usize) {
        self.cursor_col = col.min(self.cols.saturating_sub(1));
        self.pending_wrap = false;
    }

    /// Moves the cursor to an absolute row, clamped to the grid.
    pub(crate) fn set_row(&mut self, row: usize) {
        self.cursor_row = row.min(self.rows.saturating_sub(1));
        self.pending_wrap = false;
    }

    /// Moves the cursor to a zero-based position relative to origin mode.
    pub(crate) fn move_to(&mut self, row: usize, col: usize, origin_mode: bool) {
        let target_row = if origin_mode {
            self.scroll_top.saturating_add(row).min(self.scroll_bottom)
        } else {
            row.min(self.rows.saturating_sub(1))
        };
        self.address_row(target_row);
        self.set_cursor(target_row, col);
    }

    /// Moves the cursor to an absolute row relative to origin mode.
    pub(crate) fn move_row_abs(&mut self, row: usize, origin_mode: bool) {
        let target = if origin_mode {
            self.scroll_top.saturating_add(row).min(self.scroll_bottom)
        } else {
            row.min(self.rows.saturating_sub(1))
        };
        self.address_row(target);
        self.set_row(target);
    }

    /// Records an absolute move to `target`, before the cursor gets there.
    fn address_row(&mut self, target: usize) {
        if target != self.cursor_row {
            self.placement = Placement::NewRow;
        } else if self.placement == Placement::Relative {
            self.placement = Placement::SameRow;
        }
    }

    /// Moves the cursor up `count` rows.
    pub(crate) fn move_up(&mut self, count: usize, origin_mode: bool) {
        self.placement = Placement::Relative;
        let inside = self.in_scroll_region();
        let row = self.cursor_row.saturating_sub(count);
        self.cursor_row = if origin_mode || inside {
            row.max(self.scroll_top)
        } else {
            row
        };
        self.pending_wrap = false;
    }

    /// Moves the cursor down `count` rows.
    pub(crate) fn move_down(&mut self, count: usize, origin_mode: bool) {
        self.placement = Placement::Relative;
        let inside = self.in_scroll_region();
        let row = self.cursor_row.saturating_add(count);
        self.cursor_row = if origin_mode || inside {
            row.min(self.scroll_bottom)
        } else {
            row.min(self.rows.saturating_sub(1))
        };
        self.pending_wrap = false;
    }

    /// Moves the cursor left `count` columns.
    pub(crate) fn move_left(&mut self, count: usize) {
        self.cursor_col = self.cursor_col.saturating_sub(count);
        self.pending_wrap = false;
    }

    /// Moves the cursor right `count` columns.
    pub(crate) fn move_right(&mut self, count: usize) {
        self.cursor_col = self
            .cursor_col
            .saturating_add(count)
            .min(self.cols.saturating_sub(1));
        self.pending_wrap = false;
    }

    /// Sets the inclusive scrolling region and homes the cursor to its top.
    pub(crate) fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        let clamped_bottom = bottom.min(self.rows.saturating_sub(1));
        if top < clamped_bottom {
            self.scroll_top = top;
            self.scroll_bottom = clamped_bottom;
        } else {
            self.scroll_top = 0;
            self.scroll_bottom = self.rows.saturating_sub(1);
        }
        self.cursor_row = self.scroll_top;
        self.cursor_col = 0;
        self.pending_wrap = false;
    }

    /// Restores the full-screen scrolling region.
    pub(crate) fn reset_scroll_region(&mut self) {
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
    }

    /// Saves the cursor position and `style` in this grid's save slot.
    pub(crate) fn save_cursor(&mut self, style: Style) {
        self.saved_cursor = Some(SavedCursor {
            row: self.cursor_row,
            col: self.cursor_col,
            style,
        });
    }

    /// Restores the saved cursor position and returns its saved style.
    pub(crate) fn restore_cursor(&mut self) -> Option<Style> {
        self.placement = Placement::Relative;
        let saved = self.saved_cursor?;
        self.cursor_row = saved.row.min(self.rows.saturating_sub(1));
        self.cursor_col = saved.col.min(self.cols.saturating_sub(1));
        self.pending_wrap = false;
        Some(saved.style)
    }

    /// Line feed (also vertical tab and form feed): keeps the column.
    pub(crate) fn linefeed(&mut self, style: Style) -> Vec<Line> {
        self.placement = Placement::Relative;
        self.pending_wrap = false;
        let row = self.cursor_row;
        let inside = self.in_scroll_region();
        if inside && row == self.scroll_bottom {
            // The former bottom row is now followed by a blank one.
            if let Some(line) = self.cells.get_mut(row) {
                line.wrap_width = 0;
            }
            return self.scroll_up(self.scroll_top, self.scroll_bottom, 1, style);
        }
        if row.saturating_add(1) < self.rows {
            self.cursor_row = row.saturating_add(1);
        }
        Vec::new()
    }

    /// Reverse index: moves up, or scrolls the region down at its top.
    pub(crate) fn reverse_index(&mut self, style: Style) {
        self.placement = Placement::Relative;
        self.pending_wrap = false;
        let row = self.cursor_row;
        if self.in_scroll_region() && row == self.scroll_top {
            self.scroll_down(self.scroll_top, self.scroll_bottom, 1, style);
        } else if row > 0 {
            self.cursor_row = row.saturating_sub(1);
        }
    }

    /// Scrolls `[top, bottom]` up by `n`, returning rows that left the top.
    pub(crate) fn scroll_up(
        &mut self,
        top: usize,
        bottom: usize,
        n: usize,
        style: Style,
    ) -> Vec<Line> {
        if top > bottom || bottom >= self.rows || n == 0 {
            return Vec::new();
        }
        self.end_wrap_above(top);
        let height = bottom.saturating_sub(top).saturating_add(1);
        let cols = self.cols;
        let Some(region) = self.cells.get_mut(top..=bottom) else {
            return Vec::new();
        };
        if n >= height {
            let mut departing = Vec::with_capacity(height);
            for slot in region.iter_mut() {
                let blank = Line::blank(cols, style);
                departing.push(std::mem::replace(slot, blank));
            }
            return departing;
        }
        region.rotate_left(n);
        let start = height.saturating_sub(n);
        let mut departing = Vec::with_capacity(n);
        if let Some(tail) = region.get_mut(start..) {
            for slot in tail.iter_mut() {
                let blank = Line::blank(cols, style);
                departing.push(std::mem::replace(slot, blank));
            }
        }
        departing
    }

    /// Scrolls `[top, bottom]` down by `n`, blanking the revealed top rows.
    pub(crate) fn scroll_down(&mut self, top: usize, bottom: usize, n: usize, style: Style) {
        if top > bottom || bottom >= self.rows || n == 0 {
            return;
        }
        self.lose_row_start(top);
        let height = bottom.saturating_sub(top).saturating_add(1);
        let cols = self.cols;
        let Some(region) = self.cells.get_mut(top..=bottom) else {
            return;
        };
        if n >= height {
            for slot in region.iter_mut() {
                *slot = Line::blank(cols, style);
            }
            return;
        }
        region.rotate_right(n);
        if let Some(head) = region.get_mut(..n) {
            for slot in head.iter_mut() {
                *slot = Line::blank(cols, style);
            }
        }
        if let Some(last) = region.last_mut() {
            last.wrap_width = 0;
        }
    }

    /// The row above `row` no longer continues once the rows below it move.
    /// A scroll up keeps row `0` next to the history it grows.
    pub(crate) fn end_wrap_above(&mut self, row: usize) {
        if let Some(above) = row.checked_sub(1).and_then(|i| self.cells.get_mut(i)) {
            above.wrap_width = 0;
        }
    }

    /// Row `row` no longer holds what wrapped into it, even from history
    /// (TV-49, TV-52).
    pub(crate) fn lose_row_start(&mut self, row: usize) {
        if row == 0 {
            self.history_unwrapped = true;
        } else {
            self.end_wrap_above(row);
        }
    }

    /// Wraps to column zero of the next row, scrolling at the region bottom.
    pub(crate) fn wrap_next_line(&mut self, style: Style) -> Vec<Line> {
        self.placement = Placement::Relative;
        self.cursor_col = 0;
        self.pending_wrap = false;
        let row = self.cursor_row;
        let scrolls = self.in_scroll_region() && row == self.scroll_bottom;
        if (scrolls || row.saturating_add(1) < self.rows)
            && let Some(line) = self.cells.get_mut(row)
        {
            line.wrap_width = u32::try_from(self.cols).unwrap_or(0);
        }
        if scrolls {
            return self.scroll_up(self.scroll_top, self.scroll_bottom, 1, style);
        }
        if row.saturating_add(1) < self.rows {
            self.cursor_row = row.saturating_add(1);
        }
        Vec::new()
    }

    /// Resizes the grid, returning rows pushed off the top of the screen.
    pub(crate) fn resize(&mut self, new_cols: usize, new_rows: usize, style: Style) -> Vec<Line> {
        self.placement = Placement::Relative;
        let new_cols = new_cols.max(1);
        let new_rows = new_rows.max(1);
        let mut cursor_row = self.cursor_row.min(self.rows.saturating_sub(1));
        let mut departing = Vec::new();
        while self.cells.len() > new_rows && cursor_row.saturating_add(1) < self.cells.len() {
            self.cells.pop();
            self.end_wrap_above(self.cells.len());
        }
        if self.cells.len() > new_rows {
            let remove = self.cells.len().saturating_sub(new_rows);
            departing.extend(self.cells.drain(..remove));
            cursor_row = cursor_row.saturating_sub(remove);
        }
        while self.cells.len() < new_rows {
            self.end_wrap_above(self.cells.len());
            self.cells.push(Line::blank(new_cols, style));
        }
        if new_cols != self.cols {
            for row in &mut self.cells {
                resize_row(row, new_cols);
            }
        }
        self.cols = new_cols;
        self.rows = new_rows;
        self.cursor_row = cursor_row.min(new_rows.saturating_sub(1));
        self.cursor_col = self.cursor_col.min(new_cols.saturating_sub(1));
        self.pending_wrap = false;
        self.reset_scroll_region();
        if let Some(saved) = self.saved_cursor.as_mut() {
            saved.row = saved.row.min(new_rows.saturating_sub(1));
            saved.col = saved.col.min(new_cols.saturating_sub(1));
        }
        departing
    }
}

fn resize_row(row: &mut Line, new_cols: usize) {
    if row.len() < new_cols {
        row.resize(new_cols, Cell::blank());
    } else if row.len() > new_cols {
        // TV-48: a row whose text is cut no longer reaches the next one.
        if row.iter().skip(new_cols).any(Cell::is_printed) {
            row.wrap_width = 0;
        }
        row.truncate(new_cols);
        if row.last().is_some_and(Cell::is_wide_lead)
            && let Some(last) = row.last_mut()
        {
            last.clear_keeping_style();
        }
    }
}
