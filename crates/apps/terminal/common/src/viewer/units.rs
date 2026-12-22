//! The words and logical lines a multi press selects and a drag then extends
//! by (TV-22, TV-23, TV-39, TV-41, TV-42, TV-44).

use super::ViewerLogic;
use super::selection::{self, Point, Selection};

/// Cells that end a word, besides whitespace (`WORD_BREAKS`).
const WORD_BREAKS: &str = "\"'`()[]{}<>,;|";

/// Rows a word search looks at before and after the clicked one.
const MAX_WORD_ROWS: usize = 64;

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
        let lowest = self.lowest_row();
        let mut first = id;
        while first > lowest && self.wraps(first - 1) {
            first -= 1;
        }
        let mut last = id;
        while self.wraps(last) && self.row(last + 1).is_some() {
            last += 1;
        }
        (first, last)
    }

    /// Alternate screen rows never continue main screen history.
    fn lowest_row(&self) -> u64 {
        let frame = self.frame();
        if frame.alternate {
            frame.first_live()
        } else {
            frame.oldest_seq
        }
    }

    fn wraps(&self, id: u64) -> bool {
        self.wrap_width(id) > 0
    }

    /// The word covering `point`, or `None` on a break cell. It looks at most
    /// `MAX_WORD_ROWS` rows to each side, so one click stays cheap (TV-58).
    pub(super) fn word_at(&self, point: Point) -> Option<Span> {
        let cells = self.word_cells(point.row)?;
        let col = selection::cell_start(self.row(point.row), point.col);
        let at = cells.iter().position(|(cell, _)| *cell == col)?;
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
        let cell = |index: usize| {
            let (col, _) = *cells.get(index)?;
            Some(Point {
                row: point.row,
                col,
            })
        };
        let (mut start, mut end) = (cell(from)?, cell(to.checked_sub(1)?)?);
        if from == 0 {
            start = self.word_start(start);
        }
        if to == cells.len() {
            end = self.word_end(end);
        }
        Some((start, end))
    }

    /// Follows a word that reaches `start`, the first cell of its row, back.
    fn word_start(&self, mut start: Point) -> Point {
        let lowest = self.lowest_row();
        for id in (lowest..start.row).rev().take(MAX_WORD_ROWS) {
            if !self.wraps(id) {
                break;
            }
            let Some(cells) = self.word_cells(id) else {
                break;
            };
            let count = cells.iter().rev().take_while(|(_, word)| *word).count();
            let Some((col, _)) = cells.iter().rev().take(count).next_back() else {
                break;
            };
            start = Point { row: id, col: *col };
            if count < cells.len() {
                break;
            }
        }
        start
    }

    /// Follows a word that reaches `end`, the last cell of its row, forward.
    fn word_end(&self, mut end: Point) -> Point {
        for id in (end.row + 1..).take(MAX_WORD_ROWS) {
            if !self.wraps(id - 1) {
                break;
            }
            let Some(cells) = self.word_cells(id) else {
                break;
            };
            let count = cells.iter().take_while(|(_, word)| *word).count();
            let Some((col, _)) = cells.iter().take(count).next_back() else {
                break;
            };
            end = Point { row: id, col: *col };
            if count < cells.len() {
                break;
            }
        }
        end
    }

    /// The columns of row `id`, each with whether it belongs to a word.
    fn word_cells(&self, id: u64) -> Option<Vec<(u32, bool)>> {
        let cached = self.gathered(id)?;
        let next = self.gathered(id + 1);
        let cells = selection::clusters(&cached, next.as_ref());
        Some(
            cells
                .into_iter()
                .map(|(col, text)| {
                    let word = !text.trim().is_empty()
                        && !text.starts_with(|first: char| WORD_BREAKS.contains(first));
                    (col, word)
                })
                .collect(),
        )
    }
}
