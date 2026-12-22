use lattice_terminal_grid::{GridError, MAX_CELL_BYTES, Row, Run};
use lattice_view_tree::cells as view_cells;

use crate::style::Style;

/// Content of one grid cell: a cluster lead or the continuation of a wide cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CellKind {
    Cluster { text: String, width: u8 },
    Continuation,
}

/// One terminal grid cell with its style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) kind: CellKind,
    pub(crate) style: Style,
}

impl Cell {
    /// A blank default cell: U+0020 with default colors and no attributes.
    pub(crate) fn blank() -> Self {
        Self::blank_with(Style::default())
    }

    /// A blank cell carrying `style`.
    pub(crate) fn blank_with(style: Style) -> Self {
        Self {
            kind: CellKind::Cluster {
                text: " ".to_owned(),
                width: 1,
            },
            style,
        }
    }

    /// A cluster lead cell.
    pub(crate) fn cluster(text: String, width: u8, style: Style) -> Self {
        Self {
            kind: CellKind::Cluster { text, width },
            style,
        }
    }

    /// The implicit continuation half of a wide glyph.
    pub(crate) fn continuation(style: Style) -> Self {
        Self {
            kind: CellKind::Continuation,
            style,
        }
    }

    /// Replaces this cell with a blank cell keeping its current style.
    pub(crate) fn clear_keeping_style(&mut self) {
        self.kind = CellKind::Cluster {
            text: " ".to_owned(),
            width: 1,
        };
    }

    /// True for a space on default colors with no attributes.
    pub(crate) fn is_blank_default(&self) -> bool {
        matches!(
            &self.kind,
            CellKind::Cluster { text, width } if width == &1 && text == " "
        ) && self.style == Style::default()
    }

    /// True for a width-2 cluster lead.
    pub(crate) fn is_wide_lead(&self) -> bool {
        matches!(&self.kind, CellKind::Cluster { width, .. } if *width == 2)
    }

    /// True when the cell holds more than a space.
    pub(crate) fn is_printed(&self) -> bool {
        !matches!(&self.kind, CellKind::Cluster { text, .. } if text == " ")
    }

    /// True for the continuation half of a wide glyph.
    pub(crate) fn is_continuation(&self) -> bool {
        matches!(self.kind, CellKind::Continuation)
    }

    /// Returns `(text, width)` for a cluster lead, and `None` for a continuation.
    pub(crate) fn cluster_parts(&self) -> Option<(&str, u8)> {
        match &self.kind {
            CellKind::Cluster { text, width } => Some((text.as_str(), *width)),
            CellKind::Continuation => None,
        }
    }
}

/// Parses one string that must be exactly one monospace cell cluster.
pub(crate) fn parse_cluster(text: &str) -> Option<(String, u8)> {
    let segments = view_cells(text).ok()?;
    if segments.len() != 1 {
        return None;
    }
    let cluster = segments.first()?;
    let width = cluster.width();
    if !matches!(width, 1 | 2) || cluster.text().len() > MAX_CELL_BYTES || cluster.text() != text {
        return None;
    }
    Some((cluster.text().to_owned(), width))
}

/// Parses one incoming scalar as a standalone cluster.
pub(crate) fn single_cluster(scalar: char) -> Option<(String, u8)> {
    let mut buffer = [0_u8; 4];
    parse_cluster(scalar.encode_utf8(&mut buffer))
}

/// True when `scalar` is a zero-width scalar discarded without a base cluster.
pub(crate) fn is_zero_width_scalar(scalar: char) -> bool {
    let mut buffer = [0_u8; 4];
    let text = scalar.encode_utf8(&mut buffer);
    matches!(view_cells(text), Ok(segments) if segments.is_empty())
}

/// Attempts to join `scalar` onto an existing cluster text.
pub(crate) fn attach_candidate(previous: &str, scalar: char) -> Option<(String, u8)> {
    let length = previous.len().saturating_add(scalar.len_utf8());
    if length > MAX_CELL_BYTES {
        return None;
    }
    let mut candidate = String::with_capacity(length);
    candidate.push_str(previous);
    candidate.push(scalar);
    parse_cluster(&candidate)
}

struct RunAccum {
    text: String,
    style: Style,
    cells: Vec<(String, u8)>,
}

impl RunAccum {
    fn new(text: &str, width: u8, style: Style) -> Self {
        Self {
            text: text.to_owned(),
            style,
            cells: vec![(text.to_owned(), width)],
        }
    }

    fn push(&mut self, text: &str, width: u8) {
        self.text.push_str(text);
        self.cells.push((text.to_owned(), width));
    }

    fn finish(self) -> Result<Run, GridError> {
        let segments = view_cells(&self.text).map_err(|_| GridError::Unencodable)?;
        if segments.len() != self.cells.len() {
            return Err(GridError::Unencodable);
        }
        for (segment, (text, width)) in segments.iter().zip(&self.cells) {
            if segment.text() != text || segment.width() != *width {
                return Err(GridError::Unencodable);
            }
        }
        Run::try_new(self.text, self.style.fg, self.style.bg, self.style.attrs)
    }
}

/// Converts one expanded grid row into a canonical `Row` with trailing blank
/// default cells omitted and continuation cells folded into their wide lead.
pub(crate) fn row_from_cells(cells: &[Cell]) -> Result<Row, GridError> {
    if cells.first().is_some_and(Cell::is_continuation) {
        return Err(GridError::InvalidCell);
    }
    let mut end = cells.len();
    while end > 0 && cells.get(end - 1).is_some_and(Cell::is_blank_default) {
        end = end.saturating_sub(1);
    }
    if end == 0 {
        return Ok(Row::blank());
    }
    let mut runs = Vec::new();
    let mut current: Option<RunAccum> = None;
    for cell in cells.get(..end).unwrap_or(&[]) {
        let Some((text, width)) = cell.cluster_parts() else {
            continue;
        };
        match current.as_mut() {
            Some(run) if run.style == cell.style => run.push(text, width),
            _ => {
                if let Some(run) = current.take() {
                    runs.push(run.finish()?);
                }
                current = Some(RunAccum::new(text, width, cell.style));
            }
        }
    }
    if let Some(run) = current {
        runs.push(run.finish()?);
    }
    Row::try_new(runs)
}
