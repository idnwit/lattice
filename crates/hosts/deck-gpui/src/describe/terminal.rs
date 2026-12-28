//! Pure descriptions of the v1 `Lines` and `Terminal` widgets.
//!
//! Cells are segmented with the shared monospace cell model of
//! `docs/specs/app_sdk/01-view-tree-v1.md` (VT-44..51). Tones map onto design
//! tokens (`docs/design-system/tokens.json`), except `Tone::Rgb`, which is
//! data-derived terminal color (VT-38, VT-39), and `font_size`, which is the
//! protocol settings value (TSET-1). Cell box metrics derive from that font size
//! and the token monospace line metrics; they are terminal measurement data,
//! not design tokens.

use gpui::Rgba;
use lattice_view_tree::{
    CursorShape, Line, MAX_TERMINAL_COLS, MAX_TERMINAL_FONT_SIZE, MAX_TERMINAL_ROWS,
    MIN_TERMINAL_FONT_SIZE, TerminalCursor, Tone, cells,
};

use crate::describe::selection::ViewportDesc;
use crate::tokens::{ANSI, color, typo};

// TBD: tokens.json has no terminal dim-attribute opacity; this is SGR dim data,
// not a UI disabled state.
/// Text alpha multiplier of the `dim` run attribute.
pub(crate) const TERMINAL_DIM_ALPHA: f32 = 0.6;

/// Default terminal font size in points (TSET-2).
pub(crate) const DEFAULT_TERMINAL_FONT_SIZE: u32 = 13;

// tokens.json has no monospace advance-width token. OpenMono Nerd normal
// glyphs advance 600 of 1000 em, so the cell width of 0.6 em is terminal cell
// measurement derived from the protocol font size, not a design token.
/// Monospace advance width in ems (OpenMono Nerd normal cell, 600/1000 em).
const MONO_ADVANCE_RATIO: f32 = 0.6;

/// Derived monospace cell box, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellMetrics {
    /// Width of one cell.
    pub(crate) cell_w: f32,
    /// Height of one cell, including line leading.
    pub(crate) cell_h: f32,
}

/// Treats the run attribute bits of VT-40 as named attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Attrs {
    /// Bit 0: bold.
    pub(crate) bold: bool,
    /// Bit 1: dim.
    pub(crate) dim: bool,
    /// Bit 2: italic.
    pub(crate) italic: bool,
    /// Bit 3: underline.
    pub(crate) underline: bool,
}

impl Attrs {
    /// Decodes the low four attribute bits; bits 4..7 are reserved (VT-41).
    pub(crate) fn from_bits(bits: u8) -> Self {
        Self {
            bold: bits & 0b0001 != 0,
            dim: bits & 0b0010 != 0,
            italic: bits & 0b0100 != 0,
            underline: bits & 0b1000 != 0,
        }
    }
}

/// One described monospace cell: a leading cluster and its column span.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CellDesc {
    /// Zero-based grid row.
    pub(crate) row: u32,
    /// Zero-based grid column of the leading cell.
    pub(crate) col: u32,
    /// Cell span: `1`, or `2` for a wide cluster (VT-49, VT-50).
    pub(crate) width: u32,
    /// Cluster text, encoded once for wide clusters (VT-51).
    pub(crate) text: String,
    /// Resolved foreground color.
    pub(crate) fg: Rgba,
    /// Resolved background color, absent for the default terminal ground.
    pub(crate) bg: Option<Rgba>,
    /// Decoded run attributes.
    pub(crate) attrs: Attrs,
}

/// Terminal cursor description (VT-40, host rendering rule 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CursorDesc {
    /// Zero-based cursor row.
    pub(crate) row: u32,
    /// Zero-based cursor column.
    pub(crate) col: u32,
    /// Whether the cursor is drawn.
    pub(crate) visible: bool,
    /// Carried cursor shape.
    pub(crate) shape: CursorShape,
    /// Carried blink flag; v1 renders a steady cursor (host rendering rule 5).
    pub(crate) blink: bool,
    /// Cell span under the cursor: `2` on a wide leading cell.
    pub(crate) width: u32,
    /// Leading cluster text under the cursor, for block inverse contrast.
    pub(crate) text: Option<String>,
}

impl CursorDesc {
    /// Resolves the emulator default shape to a block cursor.
    pub(crate) fn resolved_shape(&self) -> CursorShape {
        match self.shape {
            CursorShape::Default | CursorShape::Block => CursorShape::Block,
            other => other,
        }
    }
}

/// Described `Terminal` widget.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TerminalDesc {
    /// Fixed column count.
    pub(crate) cols: u32,
    /// Fixed row count.
    pub(crate) rows: u32,
    /// Resolved font size in points (8–32, default 13).
    pub(crate) font_size: u32,
    /// Derived cell width.
    pub(crate) cell_w: f32,
    /// Derived cell height.
    pub(crate) cell_h: f32,
    /// Styled cells in row-major order.
    pub(crate) cells: Vec<CellDesc>,
    /// Cursor state.
    pub(crate) cursor: CursorDesc,
    /// Scroll and selection of a `TerminalView`; absent for `Terminal`.
    pub(crate) viewport: Option<ViewportDesc>,
}

/// Described `Lines` widget.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LinesDesc {
    /// Widest line width in cells.
    pub(crate) cols: u32,
    /// Line count.
    pub(crate) rows: u32,
    /// Font size in points.
    pub(crate) font_size: u32,
    /// Derived cell width.
    pub(crate) cell_w: f32,
    /// Derived cell height.
    pub(crate) cell_h: f32,
    /// Styled cells in row-major order.
    pub(crate) cells: Vec<CellDesc>,
}

/// Resolves a protocol font size, falling back to the settings default (TSET-2).
pub(crate) fn resolve_font_size(font_size: u32) -> u32 {
    if (MIN_TERMINAL_FONT_SIZE..=MAX_TERMINAL_FONT_SIZE).contains(&font_size) {
        font_size
    } else {
        DEFAULT_TERMINAL_FONT_SIZE
    }
}

/// Derives the cell box from the resolved font size and token line height.
pub(crate) fn cell_metrics(font_size: u32) -> CellMetrics {
    let size = resolve_font_size(font_size) as f32;
    let line_ratio = typo::MONO_TERM.line / typo::MONO_TERM.size;
    CellMetrics {
        cell_w: size * MONO_ADVANCE_RATIO,
        cell_h: size * line_ratio,
    }
}

/// Measures available points into clamped terminal cells.
///
/// Remainders are discarded, at least one row and column are reported, and the
/// result clamps to `MAX_TERMINAL_COLS` and `MAX_TERMINAL_ROWS` (IE-57).
pub(crate) fn measure_terminal_cells(
    available_w: f32,
    available_h: f32,
    font_size: u32,
) -> (u32, u32) {
    let metrics = cell_metrics(font_size);
    (
        floor_cells(available_w, metrics.cell_w, MAX_TERMINAL_COLS),
        floor_cells(available_h, metrics.cell_h, MAX_TERMINAL_ROWS),
    )
}

fn floor_cells(available: f32, cell: f32, max: u32) -> u32 {
    if !available.is_finite() || !cell.is_finite() || cell <= 0.0 {
        return 1;
    }
    let count = (available / cell).floor();
    if !count.is_finite() || count < 1.0 {
        1
    } else if count >= max as f32 {
        max
    } else {
        count as u32
    }
}

/// Resolves a view-tree tone to its token or data-derived color (VT-38).
pub(crate) fn tone_color(tone: Tone) -> Rgba {
    match tone {
        Tone::Default => color::FG,
        Tone::Muted => color::FG_MUTED,
        Tone::Term => color::FG_TERM,
        Tone::Dim => color::FG_DIM,
        Tone::Accent => color::ACCENT,
        Tone::Base => color::BG_0,
        Tone::Ansi(index) => ANSI.get(usize::from(index)).copied().unwrap_or(color::FG),
        Tone::Rgb { r, g, b } => Rgba {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: 1.0,
        },
    }
}

/// Describes a `Terminal` widget.
pub(crate) fn describe_terminal(
    cols: u32,
    rows: u32,
    lines: &[Line],
    cursor: &TerminalCursor,
    font_size: u32,
) -> TerminalDesc {
    let font_size = resolve_font_size(font_size);
    let metrics = cell_metrics(font_size);
    let mut cells_desc = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        cells_desc.extend(line_cells(line, row, Some(cols)));
    }
    let cursor = describe_cursor(cursor, &cells_desc);
    TerminalDesc {
        cols,
        rows,
        font_size,
        cell_w: metrics.cell_w,
        cell_h: metrics.cell_h,
        cells: cells_desc,
        cursor,
        viewport: None,
    }
}

/// Describes a `Lines` widget with the default monospace font.
pub(crate) fn describe_lines(lines: &[Line]) -> LinesDesc {
    let font_size = DEFAULT_TERMINAL_FONT_SIZE;
    let metrics = cell_metrics(font_size);
    let mut cells_desc = Vec::new();
    let mut cols = 0_u32;
    for (row, line) in lines.iter().enumerate() {
        let row = u32::try_from(row).unwrap_or(u32::MAX);
        for cell in line_cells(line, row, None) {
            cols = cols.max(cell.col.saturating_add(cell.width));
            cells_desc.push(cell);
        }
    }
    LinesDesc {
        cols,
        rows: u32::try_from(lines.len()).unwrap_or(u32::MAX),
        font_size,
        cell_w: metrics.cell_w,
        cell_h: metrics.cell_h,
        cells: cells_desc,
    }
}

fn line_cells(line: &Line, row: u32, max_cols: Option<u32>) -> Vec<CellDesc> {
    let mut out = Vec::new();
    let mut col = 0_u32;
    for run in &line.runs {
        let attrs = Attrs::from_bits(run.attrs);
        let fg = tone_color(run.tone);
        let bg = run.bg.map(tone_color);
        let Ok(clusters) = cells(&run.text) else {
            continue;
        };
        for cluster in clusters {
            let width = u32::from(cluster.width());
            if max_cols.is_some_and(|limit| col.saturating_add(width) > limit) {
                break;
            }
            out.push(CellDesc {
                row,
                col,
                width,
                text: cluster.text().to_owned(),
                fg,
                bg,
                attrs,
            });
            col = col.saturating_add(width);
        }
        if max_cols.is_some_and(|limit| col >= limit) {
            break;
        }
    }
    out
}

fn describe_cursor(cursor: &TerminalCursor, cells: &[CellDesc]) -> CursorDesc {
    let covering = cells.iter().find(|cell| {
        cell.row == cursor.row
            && cursor.col >= cell.col
            && cursor.col < cell.col.saturating_add(cell.width)
    });
    let (width, text) = match covering {
        Some(cell) if cell.col == cursor.col => (cell.width, Some(cell.text.clone())),
        _ => (1, None),
    };
    CursorDesc {
        row: cursor.row,
        col: cursor.col,
        visible: cursor.visible,
        shape: cursor.shape,
        blink: cursor.blink,
        width,
        text,
    }
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
