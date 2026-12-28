//! Groups the text cells of a grid into batches the renderer shapes at once.
//!
//! Only printable ASCII is grouped: the bundled font draws all of it, one byte
//! and one glyph per cell. Any other cluster can use a fallback font with its
//! own advance and line metrics, or several glyphs, so it is a batch alone.

use gpui::Rgba;

use crate::describe::cell_shape::cell_shape;
use crate::describe::terminal::{Attrs, CellDesc, TERMINAL_DIM_ALPHA};

/// How the cells of one batch draw their text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextStyle {
    /// Text color, already dimmed.
    pub(crate) color: Rgba,
    /// Bold weight.
    pub(crate) bold: bool,
    /// Italic slant.
    pub(crate) italic: bool,
    /// Underline in the text color.
    pub(crate) underline: bool,
}

/// Neighbour cells of one row that share a style.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextBatch {
    /// Grid row.
    pub(crate) row: u32,
    /// Column of the first cell.
    pub(crate) col: u32,
    /// Column span.
    pub(crate) width: u32,
    /// One byte per cell, or one cluster that `is_ascii` rejects.
    pub(crate) text: String,
    /// Style of every cell.
    pub(crate) style: TextStyle,
}

impl TextBatch {
    /// The batch of `cell` alone; `None` when the grid canvas draws all of it.
    fn of(cell: &CellDesc) -> Option<Self> {
        let drawn = cell.width == 1 && cell_shape(&cell.text).is_some();
        if (drawn || cell.text == " ") && !cell.attrs.underline {
            return None;
        }
        // An underlined shape keeps the font underline below its geometry.
        let text = if drawn { " " } else { &cell.text };
        Some(Self {
            row: cell.row,
            col: cell.col,
            width: cell.width,
            text: text.to_owned(),
            style: TextStyle {
                color: dimmed(cell.fg, cell.attrs),
                bold: cell.attrs.bold,
                italic: cell.attrs.italic,
                underline: cell.attrs.underline,
            },
        })
    }

    /// Whether every byte of `text` is one cell.
    pub(crate) fn is_ascii(&self) -> bool {
        self.text.is_ascii()
    }

    /// Appends `next` when it continues this batch. Skipped cells become
    /// spaces, which draw nothing unless they are underlined.
    fn join(&mut self, next: &Self) -> bool {
        let end = self.col.saturating_add(self.width);
        let gap = next.col.saturating_sub(end);
        if self.row != next.row
            || self.style != next.style
            || (gap > 0 && self.style.underline)
            || !self.is_ascii()
            || !next.is_ascii()
        {
            return false;
        }
        self.text.extend((0..gap).map(|_| ' '));
        self.text.push_str(&next.text);
        self.width = self.width.saturating_add(gap).saturating_add(next.width);
        true
    }
}

/// Plans the text of row-major `cells`, in paint order.
pub(crate) fn text_batches(cells: &[CellDesc]) -> Vec<TextBatch> {
    let mut batches: Vec<TextBatch> = Vec::new();
    for next in cells.iter().filter_map(TextBatch::of) {
        let joined = batches.last_mut().is_some_and(|last| last.join(&next));
        if !joined {
            batches.push(next);
        }
    }
    batches
}

/// The color of `fg` under the `dim` attribute.
pub(crate) fn dimmed(fg: Rgba, attrs: Attrs) -> Rgba {
    if attrs.dim {
        Rgba {
            a: fg.a * TERMINAL_DIM_ALPHA,
            ..fg
        }
    } else {
        fg
    }
}

#[cfg(test)]
#[path = "text_batch_tests.rs"]
mod tests;
