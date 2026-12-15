use lattice_view_tree::cells as view_cells;

use crate::bounds::MAX_CELL_BYTES;
use crate::error::GridError;
use crate::screen::{Color, Row, Run};

/// Logical content of one grid cell or the implicit half of a wide glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CellKind {
    Cluster { text: String, width: u8 },
    Continuation,
}

/// One grid cell with its style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) kind: CellKind,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) attrs: u8,
}

impl Cell {
    pub(crate) fn blank() -> Self {
        Self {
            kind: CellKind::Cluster {
                text: " ".to_owned(),
                width: 1,
            },
            fg: Color::Default,
            bg: Color::Default,
            attrs: 0,
        }
    }

    pub(crate) fn is_blank_default(&self) -> bool {
        matches!(
            &self.kind,
            CellKind::Cluster { text, width }
                if width == &1 && text == " "
        ) && self.fg == Color::Default
            && self.bg == Color::Default
            && self.attrs == 0
    }

    pub(crate) fn is_wide_lead(&self) -> bool {
        matches!(&self.kind, CellKind::Cluster { width, .. } if *width == 2)
    }

    pub(crate) fn is_continuation(&self) -> bool {
        matches!(self.kind, CellKind::Continuation)
    }
}

/// Splits run text into encoded cell clusters `(text, width)` using the
/// shared `lattice-view-tree` monospace cell model (VT-44/47/48/51).
///
/// The cell model discards isolated zero-width scalars with no preceding
/// cluster. A canonical run must encode its cells losslessly, so run text
/// whose segmentation discards any scalar is rejected as invalid cell text.
pub(crate) fn parse_run_cells(text: &str) -> Result<Vec<(String, u8)>, GridError> {
    if text.is_empty() {
        return Err(GridError::EmptyRun);
    }
    let segments = view_cells(text).map_err(|_| GridError::InvalidCell)?;
    let mut consumed = 0_usize;
    let mut cells = Vec::with_capacity(segments.len());
    for cell in segments {
        consumed = consumed
            .checked_add(cell.text().len())
            .ok_or(GridError::InvalidCell)?;
        if !matches!(cell.width(), 1 | 2) || cell.text().len() > MAX_CELL_BYTES {
            return Err(GridError::InvalidCell);
        }
        cells.push((cell.text().to_owned(), cell.width()));
    }
    if consumed != text.len() {
        return Err(GridError::InvalidCell);
    }
    Ok(cells)
}

/// Expands canonical run text into logical grid cells, including wide
/// continuation cells. The returned vector length is the row width in cells.
pub(crate) fn cells_from_runs(runs: &[Run]) -> Result<Vec<Cell>, GridError> {
    let mut cells = Vec::new();
    for run in runs {
        for (text, width) in parse_run_cells(run.text())? {
            let wide = width == 2;
            let text = if wide { text.clone() } else { text };
            cells.push(Cell {
                kind: CellKind::Cluster { text, width },
                fg: run.fg(),
                bg: run.bg(),
                attrs: run.attrs(),
            });
            if wide {
                cells.push(Cell {
                    kind: CellKind::Continuation,
                    fg: run.fg(),
                    bg: run.bg(),
                    attrs: run.attrs(),
                });
            }
        }
    }
    Ok(cells)
}

/// Sum of cell cluster widths in one row.
pub(crate) fn row_width(row: &Row) -> Result<usize, GridError> {
    let mut width = 0_usize;
    for run in row.runs() {
        for (_, cluster_width) in parse_run_cells(run.text())? {
            width = width
                .checked_add(usize::from(cluster_width))
                .ok_or(GridError::RowWidth)?;
        }
    }
    Ok(width)
}

struct RunBuilder {
    text: String,
    fg: Color,
    bg: Color,
    attrs: u8,
    cells: Vec<(String, u8)>,
}

impl RunBuilder {
    fn new(text: &str, width: u8, fg: Color, bg: Color, attrs: u8) -> Self {
        Self {
            text: text.to_owned(),
            fg,
            bg,
            attrs,
            cells: vec![(text.to_owned(), width)],
        }
    }

    fn matches(&self, cell: &Cell) -> bool {
        self.fg == cell.fg && self.bg == cell.bg && self.attrs == cell.attrs
    }

    fn push(&mut self, text: &str, width: u8) {
        self.text.push_str(text);
        self.cells.push((text.to_owned(), width));
    }

    fn finish(self) -> Result<Run, GridError> {
        if parse_run_cells(&self.text)? != self.cells {
            return Err(GridError::Unencodable);
        }
        Run::try_new(self.text, self.fg, self.bg, self.attrs)
    }
}

/// Builds canonical runs from a slice of grid cells.
///
/// Continuation cells are omitted from run text. When `trim_trailing_blank`
/// is true, trailing blank default cells are removed for a canonical row;
/// write spans set it false because trailing blanks inside a span are
/// significant. Adjacent same-style cells are merged only when re-parsing
/// the merged text yields the exact original cluster sequence and widths;
/// otherwise the cells are unencodable and rejected.
pub(crate) fn build_runs(cells: &[Cell], trim_trailing_blank: bool) -> Result<Vec<Run>, GridError> {
    if cells.first().is_some_and(Cell::is_continuation) {
        return Err(GridError::InvalidCell);
    }
    let mut end = cells.len();
    if trim_trailing_blank {
        while end > 0 && cells[end - 1].is_blank_default() {
            end -= 1;
        }
    }
    let mut spans: Vec<RunBuilder> = Vec::new();
    for cell in &cells[..end] {
        let CellKind::Cluster { text, width } = &cell.kind else {
            continue;
        };
        match spans.last_mut() {
            Some(span) if span.matches(cell) => span.push(text, *width),
            _ => spans.push(RunBuilder::new(text, *width, cell.fg, cell.bg, cell.attrs)),
        }
    }
    spans.into_iter().map(RunBuilder::finish).collect()
}
