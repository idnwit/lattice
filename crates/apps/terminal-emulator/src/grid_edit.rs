use crate::cell::Cell;
use crate::grid::{Grid, Placement};
use crate::line::Line;
use crate::style::Style;

/// Blanks the untouched halves of wide glyphs split by `[start, end)`.
pub(crate) fn split_wide_for_range(row: &mut [Cell], start: usize, end: usize) {
    if start > 0
        && row.get(start).is_some_and(Cell::is_continuation)
        && let Some(lead) = row.get_mut(start.saturating_sub(1))
    {
        lead.clear_keeping_style();
    }
    if row.get(start).is_some_and(Cell::is_wide_lead)
        && start.saturating_add(1) >= end
        && let Some(cont) = row.get_mut(start.saturating_add(1))
    {
        cont.clear_keeping_style();
    }
    if end < row.len()
        && row.get(end).is_some_and(Cell::is_continuation)
        && let Some(cont) = row.get_mut(end)
    {
        cont.clear_keeping_style();
    }
}

fn erase_range(row: &mut [Cell], start: usize, end: usize, style: Style) {
    let end = end.min(row.len());
    if start >= end {
        return;
    }
    split_wide_for_range(row, start, end);
    if let Some(span) = row.get_mut(start..end) {
        for slot in span {
            *slot = Cell::blank_with(style);
        }
    }
}

fn clear_orphan_wide_last(row: &mut [Cell]) {
    if row.last().is_some_and(Cell::is_wide_lead)
        && let Some(last) = row.last_mut()
    {
        last.clear_keeping_style();
    }
}

impl Grid {
    fn clear_row_index(&mut self, row: usize, style: Style) {
        self.lose_row_start(row);
        if let Some(cells) = self.cells.get_mut(row) {
            cells.wrap_width = 0;
            for cell in cells.iter_mut() {
                *cell = Cell::blank_with(style);
            }
        }
    }

    fn erase_row_range(&mut self, row: usize, start: usize, end: usize, style: Style) {
        if start == 0 && start < end && self.placement != Placement::Relative {
            self.lose_row_start(row);
        }
        if let Some(cells) = self.cells.get_mut(row) {
            if start < end && end >= cells.len() {
                cells.wrap_width = 0;
            }
            erase_range(cells, start, end, style);
        }
    }

    /// Erases display per `CSI Ps J`; mode 2 clears every cell.
    pub(crate) fn erase_display(&mut self, mode: u16, style: Style) {
        let (row, col) = self.cursor();
        match mode {
            0 => {
                self.erase_row_range(row, col, self.cols, style);
                for index in row.saturating_add(1)..self.rows {
                    self.clear_row_index(index, style);
                }
            }
            1 => {
                for index in 0..row {
                    self.clear_row_index(index, style);
                }
                self.erase_row_range(row, 0, col.saturating_add(1), style);
            }
            2 => self.clear_all(style),
            _ => {}
        }
    }

    /// Erases one line per `CSI Ps K`.
    pub(crate) fn erase_line(&mut self, mode: u16, style: Style) {
        let (row, col) = self.cursor();
        match mode {
            0 => self.erase_row_range(row, col, self.cols, style),
            1 => self.erase_row_range(row, 0, col.saturating_add(1), style),
            2 => {
                self.lose_row_start(row);
                self.erase_row_range(row, 0, self.cols, style);
            }
            _ => {}
        }
    }

    /// Erases `count` cells from the cursor without shifting (`CSI Ps X`).
    pub(crate) fn erase_cells(&mut self, count: usize, style: Style) {
        let (row, col) = self.cursor();
        let end = col.saturating_add(count).min(self.cols);
        self.erase_row_range(row, col, end, style);
    }

    /// Inserts `count` blank cells at the cursor (`CSI Ps @`).
    pub(crate) fn insert_cells(&mut self, count: usize, style: Style) {
        self.pending_wrap = false;
        let (row, col) = self.cursor();
        if col == 0 && count > 0 && self.placement == Placement::NewRow {
            self.lose_row_start(row);
        }
        let cols = self.cols;
        let Some(cells) = self.cells.get_mut(row) else {
            return;
        };
        if col >= cols || count == 0 {
            return;
        }
        let count = count.min(cols.saturating_sub(col));
        cells.wrap_width = 0;
        if cells.get(col).is_some_and(Cell::is_continuation)
            && let Some(lead) = col.checked_sub(1).and_then(|index| cells.get_mut(index))
        {
            lead.clear_keeping_style();
        }
        if let Some(tail) = cells.get_mut(col..) {
            tail.rotate_right(count);
            if let Some(head) = tail.get_mut(..count) {
                for slot in head.iter_mut() {
                    *slot = Cell::blank_with(style);
                }
            }
        }
        clear_orphan_wide_last(cells);
    }

    /// Deletes `count` cells at the cursor, shifting the rest left (`CSI Ps P`).
    pub(crate) fn delete_cells(&mut self, count: usize, style: Style) {
        self.pending_wrap = false;
        let (row, col) = self.cursor();
        let cols = self.cols;
        if col >= cols || count == 0 {
            return;
        }
        if col == 0 && self.placement == Placement::NewRow {
            self.lose_row_start(row);
        }
        let Some(cells) = self.cells.get_mut(row) else {
            return;
        };
        let end = col.saturating_add(count).min(cols);
        let removed = end.saturating_sub(col);
        if removed == 0 {
            return;
        }
        cells.wrap_width = 0;
        split_wide_for_range(cells, col, end);
        if let Some(tail) = cells.get_mut(col..) {
            tail.rotate_left(removed);
        }
        let fill_start = cols.saturating_sub(removed);
        if let Some(tail) = cells.get_mut(fill_start..) {
            for slot in tail.iter_mut() {
                *slot = Cell::blank_with(style);
            }
        }
        clear_orphan_wide_last(cells);
    }

    /// Inserts `count` blank lines at the cursor inside the scroll region.
    pub(crate) fn insert_lines(&mut self, count: usize, style: Style) {
        self.pending_wrap = false;
        if count == 0 || !self.in_scroll_region() {
            return;
        }
        let (row, _) = self.cursor();
        let bottom = self.scroll_bottom;
        let cols = self.cols;
        self.lose_row_start(row);
        let Some(region) = self.cells.get_mut(row..=bottom) else {
            return;
        };
        let height = region.len();
        if count >= height {
            for slot in region.iter_mut() {
                *slot = Line::blank(cols, style);
            }
            return;
        }
        region.rotate_right(count);
        if let Some(head) = region.get_mut(..count) {
            for slot in head.iter_mut() {
                *slot = Line::blank(cols, style);
            }
        }
        if let Some(last) = region.last_mut() {
            last.wrap_width = 0;
        }
    }

    /// Deletes `count` lines at the cursor inside the scroll region.
    pub(crate) fn delete_lines(&mut self, count: usize, style: Style) {
        self.pending_wrap = false;
        if count == 0 || !self.in_scroll_region() {
            return;
        }
        let (row, _) = self.cursor();
        let bottom = self.scroll_bottom;
        let cols = self.cols;
        self.lose_row_start(row);
        let Some(region) = self.cells.get_mut(row..=bottom) else {
            return;
        };
        let height = region.len();
        if count >= height {
            for slot in region.iter_mut() {
                *slot = Line::blank(cols, style);
            }
            return;
        }
        region.rotate_left(count);
        let start = height.saturating_sub(count);
        // The former bottom row is now followed by blanks.
        if let Some(moved) = start.checked_sub(1).and_then(|last| region.get_mut(last)) {
            moved.wrap_width = 0;
        }
        if let Some(tail) = region.get_mut(start..) {
            for slot in tail.iter_mut() {
                *slot = Line::blank(cols, style);
            }
        }
    }
}
