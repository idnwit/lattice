use std::time::Duration;

use lattice_terminal_grid::{Cursor, GridError, Row, Size, Snapshot};

use crate::bounds::MAX_REPLY_BYTES;
use crate::cell::row_from_cells;
use crate::clipboard::Clipboard;
use crate::error::EmulatorError;
use crate::grid::Grid;
use crate::keyboard::Keyboard;
use crate::line::Line;
use crate::modes::Modes;
use crate::scrollback::ScrollbackRing;
use crate::style::Style;
use crate::title::title_from_osc_bytes;

/// All private emulator state driven by one vte parser.
#[derive(Clone, Debug)]
pub(crate) struct TerminalState {
    pub(crate) main: Grid,
    pub(crate) alt: Grid,
    pub(crate) alternate_active: bool,
    pub(crate) style: Style,
    pub(crate) modes: Modes,
    pub(crate) main_keyboard: Keyboard,
    pub(crate) alt_keyboard: Keyboard,
    pub(crate) title: String,
    pub(crate) scrollback: ScrollbackRing,
    pub(crate) clipboard: Clipboard,
    pub(crate) replies: Vec<u8>,
    pub(crate) last_printed: Option<char>,
    pub(crate) sync_update_open: bool,
    pub(crate) sync_hold_deadline: Option<Duration>,
    pub(crate) last_published: Snapshot,
    pub(crate) force_replace: bool,
}

impl TerminalState {
    /// Creates a blank terminal state at `cols` by `rows`.
    pub(crate) fn new(cols: u32, rows: u32) -> Result<Self, EmulatorError> {
        let size = Size::try_new(cols, rows).map_err(|_| EmulatorError::BadSize)?;
        let cols = usize::try_from(cols).map_err(|_| EmulatorError::BadSize)?;
        let rows = usize::try_from(rows).map_err(|_| EmulatorError::BadSize)?;
        let main = Grid::new(cols, rows);
        let alt = Grid::new(cols, rows);
        let blank_rows: Vec<Row> = (0..rows).map(|_| Row::blank()).collect();
        let cursor = Cursor::new(
            0,
            0,
            true,
            lattice_terminal_grid::CursorShape::Default,
            false,
        );
        let last_published =
            Snapshot::try_new(size, blank_rows, cursor).map_err(EmulatorError::from)?;
        Ok(Self {
            main,
            alt,
            alternate_active: false,
            style: Style::default(),
            modes: Modes::default(),
            main_keyboard: Keyboard::default(),
            alt_keyboard: Keyboard::default(),
            title: String::new(),
            scrollback: ScrollbackRing::default(),
            clipboard: Clipboard::default(),
            replies: Vec::new(),
            last_printed: None,
            sync_update_open: false,
            sync_hold_deadline: None,
            last_published,
            force_replace: false,
        })
    }

    /// Active grid: alternate while `alternate_active`, otherwise main.
    pub(crate) fn active_grid(&self) -> &Grid {
        if self.alternate_active {
            &self.alt
        } else {
            &self.main
        }
    }

    /// Mutable active grid.
    pub(crate) fn active_grid_mut(&mut self) -> &mut Grid {
        if self.alternate_active {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    /// Keyboard protocol state of the active screen.
    pub(crate) fn keyboard(&self) -> &Keyboard {
        if self.alternate_active {
            &self.alt_keyboard
        } else {
            &self.main_keyboard
        }
    }

    /// Mutable keyboard protocol state of the active screen.
    pub(crate) fn keyboard_mut(&mut self) -> &mut Keyboard {
        if self.alternate_active {
            &mut self.alt_keyboard
        } else {
            &mut self.main_keyboard
        }
    }

    /// Row count of the active grid.
    pub(crate) fn rows(&self) -> usize {
        self.active_grid().rows()
    }

    /// Builds the canonical visible screen snapshot.
    pub(crate) fn snapshot(&self) -> Result<Snapshot, EmulatorError> {
        let grid = self.active_grid();
        let cols = u32::try_from(grid.cols()).map_err(|_| EmulatorError::BadSize)?;
        let rows = u32::try_from(grid.rows()).map_err(|_| EmulatorError::BadSize)?;
        let size = Size::try_new(cols, rows).map_err(|_| EmulatorError::BadSize)?;
        let canonical = grid.canonical_rows().map_err(EmulatorError::from)?;
        let (row, col) = grid.cursor();
        let cursor = Cursor::new(
            u32::try_from(row).map_err(|_| EmulatorError::Grid(GridError::CursorOutOfRange))?,
            u32::try_from(col).map_err(|_| EmulatorError::Grid(GridError::CursorOutOfRange))?,
            self.modes.cursor_visible,
            self.modes.cursor_shape,
            self.modes.cursor_blink,
        );
        Snapshot::try_new(size, canonical, cursor).map_err(EmulatorError::from)
    }

    /// Routes one printed scalar to the active grid and absorbs scrolled rows.
    pub(crate) fn print(&mut self, scalar: char) -> Result<(), EmulatorError> {
        let style = self.style;
        let auto_wrap = self.modes.auto_wrap;
        let departing = if self.alternate_active {
            self.alt.print_scalar(scalar, style, auto_wrap)
        } else {
            self.main.print_scalar(scalar, style, auto_wrap)
        };
        self.last_printed = Some(scalar);
        self.absorb_active_departing(departing)
    }

    /// Routes one line feed (LF, VT, FF, IND).
    pub(crate) fn linefeed(&mut self) -> Result<(), EmulatorError> {
        let style = self.style;
        let departing = if self.alternate_active {
            self.alt.linefeed(style)
        } else {
            self.main.linefeed(style)
        };
        self.absorb_active_departing(departing)
    }

    /// Routes a reverse index (ESC M).
    pub(crate) fn reverse_index(&mut self) {
        let style = self.style;
        if self.alternate_active {
            self.alt.reverse_index(style);
        } else {
            self.main.reverse_index(style);
        }
    }

    /// Routes a cursor-region scroll up, returning departing rows for scrollback.
    pub(crate) fn scroll_region_up(
        &mut self,
        top: usize,
        bottom: usize,
        count: usize,
    ) -> Result<(), EmulatorError> {
        let style = self.style;
        // TV-52: the last moved row is now followed by a blank one.
        self.active_grid_mut()
            .end_wrap_above(bottom.saturating_add(1));
        let departing = if self.alternate_active {
            self.alt.scroll_up(top, bottom, count, style)
        } else {
            self.main.scroll_up(top, bottom, count, style)
        };
        self.absorb_active_departing(departing)
    }

    /// Routes a cursor-region scroll down.
    pub(crate) fn scroll_region_down(&mut self, top: usize, bottom: usize, count: usize) {
        let style = self.style;
        if self.alternate_active {
            self.alt.scroll_down(top, bottom, count, style);
        } else {
            self.main.scroll_down(top, bottom, count, style);
        }
    }

    fn absorb_active_departing(&mut self, rows: Vec<Line>) -> Result<(), EmulatorError> {
        if rows.is_empty() {
            return Ok(());
        }
        let scroll_top = self.active_grid().scroll_top;
        if self.alternate_active || scroll_top != 0 {
            return Ok(());
        }
        self.append_scrollback(rows)
    }

    /// Converts departing rows and appends them to the main-screen scrollback.
    pub(crate) fn append_scrollback(&mut self, rows: Vec<Line>) -> Result<(), EmulatorError> {
        self.settle_history();
        for line in rows {
            let row = row_from_cells(&line).map_err(EmulatorError::from)?;
            self.scrollback.push(row, line.wrap_width);
        }
        Ok(())
    }

    /// Ends the wrap of the newest history row when the main screen's first
    /// row lost its start (TV-49).
    pub(crate) fn settle_history(&mut self) {
        if std::mem::take(&mut self.main.history_unwrapped) {
            self.scrollback.unwrap_newest();
        }
    }

    /// Appends reply bytes owed to the program (CPR, DA, and other queries).
    /// A reply that would pass `MAX_REPLY_BYTES` is dropped whole (TE-25).
    pub(crate) fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len().saturating_add(bytes.len()) <= MAX_REPLY_BYTES {
            self.replies.extend_from_slice(bytes);
        }
    }

    /// Sets the sanitized title from raw OSC bytes.
    pub(crate) fn set_title_bytes(&mut self, bytes: &[u8]) {
        self.title = title_from_osc_bytes(bytes);
    }
}
