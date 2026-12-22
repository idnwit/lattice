use std::time::Duration;

use lattice_terminal_grid::{GridPatch, Size, Snapshot};
use lattice_view_tree::MAX_TERMINAL_COLS;

use crate::error::EmulatorError;
use crate::input::{KeyRequest, MouseRequest};
use crate::input_key::encode_key;
use crate::input_mouse::encode_mouse;
use crate::input_paste::encode_paste;
use crate::modes::{MouseEncoding, MouseMode};
use crate::perform::{VteParser, feed};
use crate::publication::{self, Publication};
use crate::scrollback::{ScrollbackMeta, ScrollbackPage};
use crate::state::TerminalState;
use crate::style::Style;

/// Pure deterministic terminal emulator for one PTY output byte stream.
///
/// The emulator owns the visible screen, main and alternate buffers, a bounded
/// scrollback ring, title and mode state, reply bytes, and publication state.
/// It performs no I/O, reads no clock, spawns no process, and never enters
/// synchronized or network state.
pub struct Emulator {
    /// Boxed: its fixed OSC buffer holds a whole clipboard write.
    parser: Box<VteParser>,
    pub(crate) state: TerminalState,
}

impl std::fmt::Debug for Emulator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Emulator")
            .field("cols", &self.state.main.cols())
            .field("rows", &self.state.main.rows())
            .field("title", &self.state.title)
            .finish_non_exhaustive()
    }
}

impl Emulator {
    /// Constructs a blank emulator of `cols` by `rows` cells.
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadSize`] when either dimension is zero or exceeds
    /// `MAX_GRID_COLS` / `MAX_GRID_ROWS`.
    pub fn new(cols: u32, rows: u32) -> Result<Self, EmulatorError> {
        let state = TerminalState::new(cols, rows)?;
        Ok(Self {
            parser: Box::new(VteParser::new_with_size()),
            state,
        })
    }

    /// Feeds PTY output bytes at monotonic time `now`, updating visible state.
    ///
    /// Output may arrive at arbitrary byte boundaries; parser state carries
    /// across calls. `now` starts the hold timer on a synchronized update open.
    ///
    /// # Errors
    ///
    /// Any internal canonical row or snapshot validation failure.
    pub fn feed(&mut self, bytes: &[u8], now: Duration) -> Result<(), EmulatorError> {
        let fed = feed(&mut self.parser, &mut self.state, bytes, now);
        self.state.settle_history();
        fed
    }

    /// Resizes the grid to `cols` by `rows` cells.
    ///
    /// An equal size is a no-op. A changed size updates both buffers, pushes
    /// main-screen rows leaving the top into scrollback, and forces the next
    /// changed publication to use a sole `replace` patch.
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadSize`] when a dimension is zero or out of bounds.
    pub fn resize(&mut self, cols: u32, rows: u32) -> Result<(), EmulatorError> {
        let size = Size::try_new(cols, rows).map_err(|_| EmulatorError::BadSize)?;
        let new_cols = usize::try_from(size.cols()).map_err(|_| EmulatorError::BadSize)?;
        let new_rows = usize::try_from(size.rows()).map_err(|_| EmulatorError::BadSize)?;
        if new_cols == self.state.main.cols() && new_rows == self.state.main.rows() {
            return Ok(());
        }
        let departing = self.state.main.resize(new_cols, new_rows, Style::default());
        let _alt_departing = self.state.alt.resize(new_cols, new_rows, Style::default());
        self.state.append_scrollback(departing)?;
        self.state.force_replace = true;
        Ok(())
    }

    /// Returns the canonical visible screen snapshot in `GridScreen` v1 form.
    ///
    /// # Errors
    ///
    /// Any canonical row, cursor, or snapshot validation failure.
    pub fn snapshot(&self) -> Result<Snapshot, EmulatorError> {
        self.state.snapshot()
    }

    /// Returns the current column count of the grid.
    pub fn cols(&self) -> u32 {
        u32::try_from(self.state.main.cols()).unwrap_or(MAX_TERMINAL_COLS)
    }

    /// Returns the current row count of the grid.
    pub fn rows(&self) -> u32 {
        u32::try_from(self.state.main.rows()).unwrap_or(lattice_view_tree::MAX_TERMINAL_ROWS)
    }

    /// Drains reply bytes owed to the program, such as CPR, DA, and mode
    /// or color reports.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.replies)
    }

    /// Current sanitized, truncated window title.
    pub fn title(&self) -> &str {
        &self.state.title
    }

    /// Current xterm mouse reporting mode.
    pub fn mouse_mode(&self) -> MouseMode {
        self.state.modes.mouse_mode
    }

    /// Current xterm mouse coordinate encoding.
    pub fn mouse_encoding(&self) -> MouseEncoding {
        self.state.modes.mouse_encoding
    }

    /// True while DECCKM application cursor key mode is active.
    pub fn application_cursor(&self) -> bool {
        self.state.modes.application_cursor
    }

    /// True while DECPAM application keypad mode is active.
    pub fn application_keypad(&self) -> bool {
        self.state.modes.application_keypad
    }

    /// True while bracketed paste mode (`DECSET 2004`) is active.
    pub fn bracketed_paste(&self) -> bool {
        self.state.modes.bracketed_paste
    }

    /// True while a synchronized update is open (`DECSET 2026`).
    pub fn sync_update_open(&self) -> bool {
        self.state.sync_update_open
    }

    /// Current scrollback epoch and contiguous sequence interval.
    pub fn scrollback_meta(&self) -> ScrollbackMeta {
        self.state.scrollback.meta()
    }

    /// Returns one ascending scrollback page below `before_seq`.
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadRequest`] when `limit` is outside
    /// `1..=MAX_SCROLLBACK_PAGE`, or [`EmulatorError::BadEpoch`] when `epoch`
    /// is stale.
    pub fn scrollback_before(
        &self,
        epoch: u64,
        before_seq: u64,
        limit: u32,
    ) -> Result<ScrollbackPage, EmulatorError> {
        self.state.scrollback.before(epoch, before_seq, limit)
    }

    /// Per visible row, the column count at which it auto-wrapped into the
    /// next, or `0`.
    pub fn wrap_widths(&self) -> Vec<u32> {
        let rows = self.state.active_grid().cells.iter();
        rows.map(|line| line.wrap_width).collect()
    }

    /// True while the alternate screen is shown.
    pub fn alternate_screen(&self) -> bool {
        self.state.alternate_active
    }

    /// Count of accepted clipboard writes (TV-33).
    pub fn clipboard_seq(&self) -> u64 {
        self.state.clipboard.seq()
    }

    /// Text of the latest accepted clipboard write, when `seq` names it.
    pub fn clipboard_text(&self, seq: u64) -> Option<&str> {
        self.state.clipboard.text(seq)
    }

    /// Encodes one semantic key request using current emulator modes and the
    /// keyboard protocol flags of the active screen.
    ///
    /// Release actions return zero bytes; a malformed `Character` payload
    /// returns [`EmulatorError::BadRequest`].
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadRequest`] for a `Character` payload that is not
    /// exactly one Unicode scalar value.
    pub fn encode_key(&self, request: &KeyRequest) -> Result<Vec<u8>, EmulatorError> {
        encode_key(&self.state.modes, self.state.keyboard().flags(), request)
    }

    /// Sanitizes and optionally brackets one paste payload.
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadRequest`] when the input text exceeds
    /// `IE_MAX_PASTE_BYTES` in UTF-8 bytes.
    pub fn encode_paste(&self, text: &str) -> Result<Vec<u8>, EmulatorError> {
        encode_paste(&self.state.modes, text)
    }

    /// Encodes one semantic mouse request using active mode and encoding.
    ///
    /// Requests while reporting is `none`, motion filtered by the mode, and
    /// coordinates at or beyond the grid edge encode zero bytes. Invalid
    /// action/button pairs return [`EmulatorError::BadRequest`].
    ///
    /// # Errors
    ///
    /// [`EmulatorError::BadRequest`] for an invalid action/button pair or a
    /// legacy coordinate outside the byte encoding range.
    pub fn encode_mouse(&self, request: &MouseRequest) -> Result<Vec<u8>, EmulatorError> {
        let cols = self.cols();
        let rows = self.rows();
        encode_mouse(&self.state.modes, cols, rows, request)
    }

    /// Runs one publication point; see [`Publication`].
    ///
    /// # Errors
    ///
    /// Any canonical snapshot or patch validation failure.
    pub fn publication(&mut self, now: Duration) -> Result<Publication, EmulatorError> {
        publication::publish(&mut self.state, now)
    }

    /// Convenience patch form of [`Emulator::publication`].
    ///
    /// Returns `None` while held or unchanged, otherwise the changed patch.
    ///
    /// # Errors
    ///
    /// Any canonical snapshot or patch validation failure.
    pub fn take_patch(&mut self, now: Duration) -> Result<Option<GridPatch>, EmulatorError> {
        match self.publication(now)? {
            Publication::Patch(patch) => Ok(Some(patch)),
            Publication::Held { .. } | Publication::Unchanged => Ok(None),
        }
    }
}
