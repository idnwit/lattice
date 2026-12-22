use crate::cell::{Cell, CellKind, attach_candidate, is_zero_width_scalar, single_cluster};
use crate::grid::{Grid, Placement};
use crate::grid_edit::split_wide_for_range;
use crate::line::Line;
use crate::style::Style;

impl Grid {
    /// Prints one decoded scalar, attaching zero-width scalars and cluster
    /// continuations to the preceding cell. Returns rows pushed off the top.
    pub(crate) fn print_scalar(
        &mut self,
        scalar: char,
        style: Style,
        auto_wrap: bool,
    ) -> Vec<Line> {
        let previous = self.previous_cluster();
        if scalar.is_ascii_graphic() {
            return self.print_ascii(scalar, style, auto_wrap, previous);
        }
        self.print_unicode(scalar, style, auto_wrap, previous)
    }

    fn print_ascii(
        &mut self,
        scalar: char,
        style: Style,
        auto_wrap: bool,
        previous: Option<(usize, usize)>,
    ) -> Vec<Line> {
        if let Some((row, col)) = previous
            && let Some(previous_text) = self.cluster_text(row, col)
            && !previous_text.is_ascii()
            && let Some((text, width)) = attach_candidate(previous_text, scalar)
        {
            return self.attach_cluster(row, col, text, width, style, auto_wrap);
        }
        self.write_cluster(scalar.to_string(), 1, style, auto_wrap)
    }

    fn print_unicode(
        &mut self,
        scalar: char,
        style: Style,
        auto_wrap: bool,
        previous: Option<(usize, usize)>,
    ) -> Vec<Line> {
        if let Some((row, col)) = previous {
            if let Some(previous_text) = self.cluster_text(row, col)
                && let Some((text, width)) = attach_candidate(previous_text, scalar)
            {
                return self.attach_cluster(row, col, text, width, style, auto_wrap);
            }
            if is_zero_width_scalar(scalar) {
                return Vec::new();
            }
        }
        let Some((text, width)) = single_cluster(scalar) else {
            return Vec::new();
        };
        self.write_cluster(text, width, style, auto_wrap)
    }

    fn previous_cluster(&self) -> Option<(usize, usize)> {
        let row = self.cursor_row;
        let cells = self.cells.get(row)?;
        let mut col = if self.pending_wrap {
            self.cursor_col
        } else {
            if self.cursor_col == 0 {
                return None;
            }
            self.cursor_col.saturating_sub(1)
        };
        if cells.get(col)?.is_continuation() {
            col = col.checked_sub(1)?;
        }
        if cells.get(col)?.is_continuation() {
            return None;
        }
        Some((row, col))
    }

    fn cluster_text(&self, row: usize, col: usize) -> Option<&str> {
        self.cells
            .get(row)?
            .get(col)?
            .cluster_parts()
            .map(|(text, _)| text)
    }

    fn attach_cluster(
        &mut self,
        row: usize,
        col: usize,
        text: String,
        width: u8,
        style: Style,
        auto_wrap: bool,
    ) -> Vec<Line> {
        let old_width = self
            .cells
            .get(row)
            .and_then(|r| r.get(col))
            .and_then(Cell::cluster_parts)
            .map(|(_, w)| w);
        let Some(old_width) = old_width else {
            return Vec::new();
        };
        if width == old_width {
            if let Some(cell) = self.cells.get_mut(row).and_then(|r| r.get_mut(col)) {
                cell.kind = CellKind::Cluster { text, width };
            }
            return Vec::new();
        }
        if width < old_width {
            self.narrow_cluster(row, col, text, width, usize::from(old_width));
            return Vec::new();
        }
        self.widen_cluster(row, col, text, width, style, auto_wrap);
        Vec::new()
    }

    fn narrow_cluster(&mut self, row: usize, col: usize, text: String, width: u8, old: usize) {
        if let Some(cell) = self.cells.get_mut(row).and_then(|r| r.get_mut(col)) {
            cell.kind = CellKind::Cluster { text, width };
        }
        if let Some(cont) = self
            .cells
            .get_mut(row)
            .and_then(|r| r.get_mut(col.saturating_add(1)))
        {
            cont.clear_keeping_style();
        }
        if !self.pending_wrap && self.cursor_col == col.saturating_add(old) {
            self.cursor_col = col.saturating_add(usize::from(width));
            self.cursor_col = self.cursor_col.min(self.cols.saturating_sub(1));
        }
    }

    fn widen_cluster(
        &mut self,
        row: usize,
        col: usize,
        text: String,
        width: u8,
        style: Style,
        auto_wrap: bool,
    ) {
        let Some(next) = col.checked_add(1) else {
            return;
        };
        if next >= self.cols {
            return;
        }
        let cell_style = self
            .cells
            .get(row)
            .and_then(|r| r.get(col))
            .map_or(style, |cell| cell.style);
        if let Some(cells) = self.cells.get_mut(row) {
            split_wide_for_range(cells, next, next.saturating_add(1));
            if let Some(cell) = cells.get_mut(col) {
                cell.kind = CellKind::Cluster { text, width };
                cell.style = cell_style;
            }
            if let Some(cont) = cells.get_mut(next) {
                *cont = Cell::continuation(cell_style);
            }
        }
        if !self.pending_wrap {
            let after = col.saturating_add(2);
            if after >= self.cols {
                self.cursor_col = self.cols.saturating_sub(1);
                self.pending_wrap = auto_wrap;
            } else {
                self.cursor_col = after;
            }
        }
    }

    fn write_cluster(
        &mut self,
        text: String,
        width: u8,
        style: Style,
        auto_wrap: bool,
    ) -> Vec<Line> {
        let width = usize::from(width);
        if width == 0 || width > self.cols {
            return Vec::new();
        }
        let mut departing = Vec::new();
        if self.pending_wrap {
            if auto_wrap {
                departing.extend(self.wrap_next_line(style));
            } else {
                self.pending_wrap = false;
            }
        }
        if auto_wrap && self.cursor_col.saturating_add(width) > self.cols {
            departing.extend(self.wrap_next_line(style));
        }
        if self.cursor_col.saturating_add(width) > self.cols {
            return departing;
        }
        self.overwrite_cells(&text, width, style);
        self.advance_cursor(width, auto_wrap);
        departing
    }

    fn overwrite_cells(&mut self, text: &str, width: usize, style: Style) {
        let row = self.cursor_row;
        let col = self.cursor_col;
        if col == 0 && self.placement == Placement::NewRow {
            self.lose_row_start(row);
        }
        let Some(cells) = self.cells.get_mut(row) else {
            return;
        };
        let end = col.saturating_add(width).min(cells.len());
        if end == cells.len() {
            cells.wrap_width = 0;
        }
        split_wide_for_range(cells, col, end);
        if let Some(cell) = cells.get_mut(col) {
            *cell = Cell::cluster(text.to_owned(), u8::try_from(width).unwrap_or(1), style);
        }
        if width == 2
            && let Some(cont) = cells.get_mut(col.saturating_add(1))
        {
            *cont = Cell::continuation(style);
        }
    }

    fn advance_cursor(&mut self, width: usize, auto_wrap: bool) {
        if self.cursor_col.saturating_add(width) >= self.cols {
            self.cursor_col = self.cols.saturating_sub(1);
            self.pending_wrap = auto_wrap;
        } else {
            self.cursor_col = self.cursor_col.saturating_add(width);
            self.pending_wrap = false;
        }
    }
}
