use lattice_view_tree::cells as view_cells;

use crate::bounds::MAX_CELL_BYTES;
use crate::error::GridError;
use crate::screen::{Color, Row, Run};

/// Logical content of one grid cell or the implicit half of a wide glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellKind {
    Cluster {
        bytes: [u8; MAX_CELL_BYTES],
        len: u8,
        width: u8,
    },
    Continuation,
}

/// One grid cell with its style (inline `Copy`, zero per-cell heap allocations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) kind: CellKind,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) attrs: u8,
}

const BLANK_BYTES: [u8; MAX_CELL_BYTES] = {
    let mut buf = [0_u8; MAX_CELL_BYTES];
    buf[0] = b' ';
    buf
};

impl Cell {
    pub(crate) const fn blank() -> Self {
        Self {
            kind: CellKind::Cluster {
                bytes: BLANK_BYTES,
                len: 1,
                width: 1,
            },
            fg: Color::Default,
            bg: Color::Default,
            attrs: 0,
        }
    }

    pub(crate) fn from_cluster(
        text: &str,
        width: u8,
        fg: Color,
        bg: Color,
        attrs: u8,
    ) -> Result<Self, GridError> {
        let src = text.as_bytes();
        if src.len() > MAX_CELL_BYTES {
            return Err(GridError::InvalidCell);
        }
        let mut bytes = [0_u8; MAX_CELL_BYTES];
        bytes[..src.len()].copy_from_slice(src);
        let len = u8::try_from(src.len()).map_err(|_| GridError::InvalidCell)?;
        Ok(Self {
            kind: CellKind::Cluster { bytes, len, width },
            fg,
            bg,
            attrs,
        })
    }

    pub(crate) fn text(&self) -> Option<(&str, u8)> {
        let CellKind::Cluster { bytes, len, width } = &self.kind else {
            return None;
        };
        let s = std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or("");
        Some((s, *width))
    }

    pub(crate) fn text_len(&self) -> usize {
        match &self.kind {
            CellKind::Cluster { len, .. } => usize::from(*len),
            CellKind::Continuation => 0,
        }
    }

    pub(crate) fn is_blank_default(&self) -> bool {
        matches!(
            &self.kind,
            CellKind::Cluster { bytes, len: 1, width: 1 } if bytes[0] == b' '
        ) && self.fg == Color::Default
            && self.bg == Color::Default
            && self.attrs == 0
    }

    pub(crate) const fn is_wide_lead(&self) -> bool {
        matches!(&self.kind, CellKind::Cluster { width: 2, .. })
    }

    pub(crate) const fn is_continuation(&self) -> bool {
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
        let text = run.text();
        if !text.is_empty() && text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
            for &b in text.as_bytes() {
                let mut bytes = [0_u8; MAX_CELL_BYTES];
                bytes[0] = b;
                cells.push(Cell {
                    kind: CellKind::Cluster {
                        bytes,
                        len: 1,
                        width: 1,
                    },
                    fg: run.fg(),
                    bg: run.bg(),
                    attrs: run.attrs(),
                });
            }
            continue;
        }
        for (cluster, width) in parse_run_cells(text)? {
            cells.push(Cell::from_cluster(
                &cluster,
                width,
                run.fg(),
                run.bg(),
                run.attrs(),
            )?);
            if width == 2 {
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
        let Some((text, width)) = cell.text() else {
            continue;
        };
        match spans.last_mut() {
            Some(span) if span.matches(cell) => span.push(text, width),
            _ => spans.push(RunBuilder::new(text, width, cell.fg, cell.bg, cell.attrs)),
        }
    }
    spans.into_iter().map(RunBuilder::finish).collect()
}
