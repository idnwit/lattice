//! The words and logical lines a multi press selects and a drag then extends
//! by (TV-22, TV-23, TV-39, TV-41, TV-42, TV-44).

use super::ViewerLogic;
use super::cache::CachedRow;
use super::selection::{self, Point, Selection};

/// Cells that end a word, besides whitespace (`WORD_BREAKS`).
const WORD_BREAKS: &str = "\"'`()[]{}<>,;|";

/// What a drag extends the selection by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unit {
    Cell,
    Word,
    Line,
}

/// A local selection drag from the pressed cell.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    pub(super) anchor: Point,
    pub(super) unit: Unit,
}

/// First and last cell of one unit, both inclusive.
type Span = (Point, Point);

impl ViewerLogic {
    /// The selection from the unit under `anchor` to the unit under `head`.
    pub(super) fn span(&self, drag: Drag, head: Point) -> Selection {
        let (first, last) = self.unit_at(drag.unit, drag.anchor);
        let (start, end) = self.unit_at(drag.unit, head);
        if head < drag.anchor {
            Selection {
                anchor: last,
                head: start,
            }
        } else {
            Selection {
                anchor: first,
                head: end,
            }
        }
    }

    /// The unit covering `point`; a cell that is in no word stands alone.
    fn unit_at(&self, unit: Unit, point: Point) -> Span {
        match unit {
            Unit::Cell => (point, point),
            Unit::Word => self.word_at(point).unwrap_or((point, point)),
            Unit::Line => {
                let (first, last) = self.logical_line(point.row);
                let start = Point { row: first, col: 0 };
                let end = Point {
                    row: last,
                    col: self.size().0.saturating_sub(1),
                };
                (start, end)
            }
        }
    }

    /// First and last row of the cached logical line holding `id`.
    fn logical_line(&self, id: u64) -> (u64, u64) {
        let frame = self.frame();
        // Alternate screen rows never continue main screen history.
        let lowest = if frame.alternate {
            frame.first_live()
        } else {
            frame.oldest_seq
        };
        let wraps = |id: u64| self.gathered(id).is_some_and(|row| row.wrapped);
        let mut first = id;
        while first > lowest && wraps(first - 1) {
            first -= 1;
        }
        let mut last = id;
        while wraps(last) && self.row(last + 1).is_some() {
            last += 1;
        }
        (first, last)
    }

    /// The word covering `point`, or `None` on a break cell.
    pub(super) fn word_at(&self, point: Point) -> Option<Span> {
        let (first, last) = self.logical_line(point.row);
        let rows: Vec<Option<CachedRow>> = (first..=last).map(|id| self.gathered(id)).collect();
        let cells: Vec<(Point, bool)> = (first..=last)
            .zip(&rows)
            .enumerate()
            .flat_map(|(index, (id, row))| {
                let next = rows.get(index + 1).and_then(Option::as_ref);
                self.word_cells(id, row.as_ref(), next)
            })
            .collect();
        let start = selection::cell_start(self.row(point.row), point.col);
        let at = cells.iter().position(|(cell, _)| {
            *cell
                == Point {
                    row: point.row,
                    col: start,
                }
        })?;
        if !cells.get(at)?.1 {
            return None;
        }
        let from = cells[..at]
            .iter()
            .rposition(|(_, word)| !word)
            .map_or(0, |index| index + 1);
        let to = cells[at..]
            .iter()
            .position(|(_, word)| !word)
            .map_or(cells.len(), |count| at + count);
        Some((cells.get(from)?.0, cells.get(to.checked_sub(1)?)?.0))
    }

    /// The cells of one row, each with whether it belongs to a word.
    fn word_cells(
        &self,
        id: u64,
        row: Option<&CachedRow>,
        next: Option<&CachedRow>,
    ) -> Vec<(Point, bool)> {
        let Some(cached) = row else {
            return Vec::new();
        };
        selection::clusters(cached, next, self.size().0)
            .into_iter()
            .map(|(col, text)| {
                let word = !text.trim().is_empty()
                    && !text.starts_with(|first: char| WORD_BREAKS.contains(first));
                (Point { row: id, col }, word)
            })
            .collect()
    }
}
