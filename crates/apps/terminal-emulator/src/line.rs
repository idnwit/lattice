//! One expanded grid row and its auto-wrap flag.

use std::ops::{Deref, DerefMut};

use crate::cell::Cell;
use crate::style::Style;

/// The cells of one row. Dereferences to its cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    cells: Vec<Cell>,
    /// Column count at which printing auto-wrapped this row into the next
    /// one, or `0` when it did not (TV-47).
    pub(crate) wrap_width: u32,
}

impl Line {
    /// An unwrapped row of `cols` blank cells carrying `style`.
    pub(crate) fn blank(cols: usize, style: Style) -> Self {
        Self {
            cells: vec![Cell::blank_with(style); cols],
            wrap_width: 0,
        }
    }
}

impl Deref for Line {
    type Target = Vec<Cell>;

    fn deref(&self) -> &Vec<Cell> {
        &self.cells
    }
}

impl DerefMut for Line {
    fn deref_mut(&mut self) -> &mut Vec<Cell> {
        &mut self.cells
    }
}
