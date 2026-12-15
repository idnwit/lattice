use serde::{Deserialize, Serialize};

use crate::bounds::{ATTR_RESERVED_MASK, MAX_GRID_COLS, MAX_GRID_ROWS, MAX_GRID_SNAPSHOT_BYTES};
use crate::cell;
use crate::error::GridError;

/// Terminal color: default, palette index 0–255, or true-color RGB.
///
/// Variant order is the normative wire encoding: `0 = default`,
/// `1 = palette(u8)`, `2 = rgb { r, g, b }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Color {
    /// Terminal default color.
    Default,
    /// Palette index `0`–`255`.
    Palette(u8),
    /// True-color RGB components.
    Rgb {
        /// Red component.
        r: u8,
        /// Green component.
        g: u8,
        /// Blue component.
        b: u8,
    },
}

/// Cursor shape; variant order is `0 = default`, `1 = block`,
/// `2 = underline`, `3 = bar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CursorShape {
    /// Emulator default shape.
    Default,
    /// Solid block.
    Block,
    /// Underline.
    Underline,
    /// Vertical bar.
    Bar,
}

/// Cursor state; coordinates are zero-based cell positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    row: u32,
    col: u32,
    visible: bool,
    shape: CursorShape,
    blink: bool,
}

impl Cursor {
    /// Constructs a cursor record; bounds are checked by [`Snapshot`].
    pub const fn new(row: u32, col: u32, visible: bool, shape: CursorShape, blink: bool) -> Self {
        Self {
            row,
            col,
            visible,
            shape,
            blink,
        }
    }

    /// Zero-based cursor row.
    pub const fn row(self) -> u32 {
        self.row
    }

    /// Zero-based cursor column.
    pub const fn col(self) -> u32 {
        self.col
    }

    /// Whether the cursor is visible.
    pub const fn visible(self) -> bool {
        self.visible
    }

    /// Cursor shape.
    pub const fn shape(self) -> CursorShape {
        self.shape
    }

    /// Whether the cursor blinks.
    pub const fn blink(self) -> bool {
        self.blink
    }
}

/// Grid dimensions in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Size {
    cols: u32,
    rows: u32,
}

impl Size {
    /// Constructs validated grid dimensions within the grid bounds.
    ///
    /// # Errors
    ///
    /// [`GridError::InvalidSize`] when `cols` or `rows` is zero or above
    /// `MAX_GRID_COLS` / `MAX_GRID_ROWS`.
    pub fn try_new(cols: u32, rows: u32) -> Result<Self, GridError> {
        if cols == 0 || cols > MAX_GRID_COLS || rows == 0 || rows > MAX_GRID_ROWS {
            return Err(GridError::InvalidSize);
        }
        Ok(Self { cols, rows })
    }

    /// Column count.
    pub const fn cols(self) -> u32 {
        self.cols
    }

    /// Row count.
    pub const fn rows(self) -> u32 {
        self.rows
    }
}

/// One styled run of cell clusters: `{ text, fg, bg, attrs }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Run {
    text: String,
    fg: Color,
    bg: Color,
    attrs: u8,
}

impl Run {
    /// Constructs a validated canonical run.
    ///
    /// # Errors
    ///
    /// [`GridError::ReservedAttrs`] for nonzero reserved attribute bits,
    /// [`GridError::EmptyRun`] for empty text, or [`GridError::InvalidCell`]
    /// for invalid cell cluster text.
    pub fn try_new(
        text: impl Into<String>,
        fg: Color,
        bg: Color,
        attrs: u8,
    ) -> Result<Self, GridError> {
        if attrs & ATTR_RESERVED_MASK != 0 {
            return Err(GridError::ReservedAttrs);
        }
        let text = text.into();
        if text.is_empty() {
            return Err(GridError::EmptyRun);
        }
        cell::parse_run_cells(&text)?;
        Ok(Self {
            text,
            fg,
            bg,
            attrs,
        })
    }

    /// Concatenated cluster text of the run.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Foreground color.
    pub const fn fg(&self) -> Color {
        self.fg
    }

    /// Background color.
    pub const fn bg(&self) -> Color {
        self.bg
    }

    /// Attribute bits.
    pub const fn attrs(&self) -> u8 {
        self.attrs
    }
}

/// One canonical screen row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    runs: Vec<Run>,
}

impl Row {
    /// Constructs a canonical row from runs.
    ///
    /// # Errors
    ///
    /// [`GridError::RunStyleSplit`] for adjacent equal-style runs or
    /// [`GridError::TrailingBlank`] when the row ends in a blank default
    /// cell.
    pub fn try_new(runs: Vec<Run>) -> Result<Self, GridError> {
        for pair in runs.windows(2) {
            let (left, right) = (&pair[0], &pair[1]);
            if left.fg() == right.fg() && left.bg() == right.bg() && left.attrs() == right.attrs() {
                return Err(GridError::RunStyleSplit);
            }
        }
        if let Some(last) = runs.last() {
            let clusters = cell::parse_run_cells(last.text())?;
            if let Some((text, width)) = clusters.last()
                && *width == 1
                && text == " "
                && last.fg() == Color::Default
                && last.bg() == Color::Default
                && last.attrs() == 0
            {
                return Err(GridError::TrailingBlank);
            }
        }
        Ok(Self { runs })
    }

    /// The canonical blank row with an empty run list.
    pub fn blank() -> Self {
        Self { runs: Vec::new() }
    }

    /// Runs from left to right.
    pub fn runs(&self) -> &[Run] {
        &self.runs
    }
}

/// Complete canonical visible screen: `{ size, rows, cursor }`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    size: Size,
    rows: Vec<Row>,
    cursor: Cursor,
}

impl Snapshot {
    /// Constructs and validates a canonical snapshot (INV-GS-1).
    ///
    /// # Errors
    ///
    /// [`GridError::RowCount`], [`GridError::RowWidth`],
    /// [`GridError::CursorOutOfRange`], row/cell validation errors, or
    /// [`GridError::Bound`] when the canonical encoding exceeds
    /// `MAX_GRID_SNAPSHOT_BYTES`.
    pub fn try_new(size: Size, rows: Vec<Row>, cursor: Cursor) -> Result<Self, GridError> {
        let expected_rows = usize::try_from(size.rows()).map_err(|_| GridError::InvalidSize)?;
        if rows.len() != expected_rows {
            return Err(GridError::RowCount);
        }
        let max_cols = usize::try_from(size.cols()).map_err(|_| GridError::InvalidSize)?;
        for row in &rows {
            if cell::row_width(row)? > max_cols {
                return Err(GridError::RowWidth);
            }
        }
        let cursor_row = usize::try_from(cursor.row()).map_err(|_| GridError::CursorOutOfRange)?;
        let cursor_col = usize::try_from(cursor.col()).map_err(|_| GridError::CursorOutOfRange)?;
        if cursor_row >= expected_rows || cursor_col >= max_cols {
            return Err(GridError::CursorOutOfRange);
        }
        let snapshot = Self { size, rows, cursor };
        if crate::codec::encode_snapshot(&snapshot).len() > MAX_GRID_SNAPSHOT_BYTES {
            return Err(GridError::Bound {
                what: "snapshot_bytes",
            });
        }
        Ok(snapshot)
    }

    /// Grid dimensions.
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Canonical rows from top to bottom.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Cursor state.
    pub const fn cursor(&self) -> Cursor {
        self.cursor
    }
}
