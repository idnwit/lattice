//! The pure terminal viewer: what it shows and what it does locally, per
//! `docs/specs/apps/01-terminal-viewport.md`.

mod cache;
mod copy;
mod input;
mod query;
mod render;
mod routing;
mod selection;
mod units;
mod viewport;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use lattice_app_package::{SettingValue, SettingsSnapshot};
use lattice_terminal_grid::Row;
use lattice_view_tree::{
    CellRange, Line, MAX_TERMINAL_FONT_SIZE, MIN_TERMINAL_FONT_SIZE, TerminalCursor, ViewNode,
    ViewTree, Widget,
};

use self::cache::{Cache, CachedRow};
use self::copy::CopyJob;
use self::query::Pending;
use self::selection::Selection;
use self::units::Drag;
use self::viewport::{Frame, Position};
use crate::error::TermError;
use crate::state::{TerminalState, decode_terminal_state};
use lattice_input_events::MouseButton;

/// Root terminal view-node key.
pub const KEY_TERMINAL: &str = "terminal";
/// Name of the font size setting.
const FONT_SIZE: &str = "font_size";
/// Terminal font size in points without a readable setting (TSET-2).
pub const DEFAULT_FONT_SIZE: u32 = 13;

/// One viewer-emitted terminal action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerAction {
    method: &'static str,
    payload: Vec<u8>,
}

impl ViewerAction {
    /// The final action segment.
    pub const fn method(&self) -> &'static str {
        self.method
    }

    /// Canonical postcard payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// One read-only query to queue with the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewerQuery {
    method: &'static str,
    payload: Vec<u8>,
}

impl ViewerQuery {
    /// The final action segment.
    pub const fn method(&self) -> &'static str {
        self.method
    }

    /// Canonical postcard payload bytes.
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }
}

/// What the adapter must do after one viewer call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outputs {
    /// Intents for the runner; only `handle` produces them.
    pub actions: Vec<ViewerAction>,
    /// At most one query to queue.
    pub query: Option<ViewerQuery>,
    /// Text for the `write_clipboard` effect; never produced by `load`.
    pub clipboard: Option<String>,
    /// Title and body for the `notify` effect; never produced by `load`.
    pub notice: Option<(&'static str, &'static str)>,
}

/// Pure viewer-side terminal logic. Its scroll position and selection are
/// never synchronized.
#[derive(Debug)]
pub struct ViewerLogic {
    state: Option<TerminalState>,
    font_size: u32,
    position: Position,
    cache: Cache,
    selection: Option<Selection>,
    /// Selected rows that were on the live screen, to detect a change (TV-25).
    watched: BTreeMap<u64, Row>,
    /// The local selection drag in progress.
    drag: Option<Drag>,
    /// Buttons whose press the program got and whose release it is owed.
    held: Vec<MouseButton>,
    pending: Option<Pending>,
    copy: Option<CopyJob>,
    /// Copies started, the source of their ids.
    copies: u64,
    /// A copy ended and its notice is not sent yet (TV-56).
    copy_lost: bool,
    clipboard_seen: u64,
    clipboard_wanted: bool,
}

impl ViewerLogic {
    /// Creates an empty viewer before the first state load.
    pub fn new() -> Self {
        Self {
            state: None,
            font_size: DEFAULT_FONT_SIZE,
            position: Position::Live,
            cache: Cache::default(),
            selection: None,
            watched: BTreeMap::new(),
            drag: None,
            held: Vec::new(),
            pending: None,
            copy: None,
            copies: 0,
            copy_lost: false,
            clipboard_seen: 0,
            clipboard_wanted: false,
        }
    }

    /// Loads canonical validated terminal state bytes.
    ///
    /// # Errors
    ///
    /// [`TermError::InvalidState`] for malformed or invalid bytes; the
    /// previous state is kept.
    pub fn load(&mut self, bytes: &[u8]) -> Result<Outputs, TermError> {
        let state = decode_terminal_state(bytes)?;
        let previous = self.state.replace(state);
        self.follow(previous.as_ref());
        Ok(Outputs {
            query: self.next_query(),
            ..Outputs::default()
        })
    }

    /// Applies the canonical `SettingsSnapshot` bytes of the host; the scroll
    /// position and the selection stay (TSET-1 to TSET-3).
    pub fn settings_changed(&mut self, snapshot: &[u8]) {
        self.font_size = font_size_of(snapshot).unwrap_or(DEFAULT_FONT_SIZE);
    }

    /// Carries the local view over to a newly loaded state.
    fn follow(&mut self, previous: Option<&TerminalState>) {
        let Some(state) = &self.state else {
            return;
        };
        let clipboard_seq = state.clipboard_seq();
        let Some(previous) = previous else {
            // TV-36: the first state only sets the baseline.
            self.clipboard_seen = clipboard_seq;
            return;
        };
        let moved = previous.next_seq() != state.next_seq()
            || previous.snapshot().rows().first() != state.snapshot().rows().first();
        let restarted = previous.epoch() != state.epoch() || state.next_seq() < previous.next_seq();
        let switched = previous.alternate_screen() != state.alternate_screen();
        let resized = previous.snapshot().size().cols() != state.snapshot().size().cols();
        if clipboard_seq != self.clipboard_seen {
            // TV-55: a newer write wins over a copy still gathering.
            self.lose_copy();
            self.clipboard_wanted = clipboard_seq > self.clipboard_seen;
            self.clipboard_seen = clipboard_seq;
        }
        if restarted {
            self.reset_history();
        }
        if switched {
            self.clear_selection();
        }
        if switched || resized {
            self.position = Position::Live;
        }
        if moved {
            // TV-64: the runner may have ended that row's wrap; fetch it again.
            self.cache.drop_wrapped(previous.next_seq().checked_sub(1));
        }
        let frame = self.frame();
        self.position = self.position.clamped(frame);
        self.cache.drop_below(frame.oldest_seq);
        self.check_selection();
    }

    /// TV-19: forgets everything tied to history identities.
    fn reset_history(&mut self) {
        self.cache.clear();
        self.position = Position::Live;
        self.lose_copy();
        self.clear_selection();
    }

    /// Ends a copy still gathering; the next effect call reports it.
    fn lose_copy(&mut self) {
        self.copy_lost |= self.copy.take().is_some();
    }

    /// Never replaces the notice of this call; that one waits for the next.
    fn report_lost_copy(&mut self, out: &mut Outputs) {
        if out.notice.is_none() && std::mem::take(&mut self.copy_lost) {
            out.notice = Some(copy::LOST_NOTICE);
        }
    }

    fn clear_selection(&mut self) {
        self.selection = None;
        self.watched.clear();
        self.drag = None;
    }

    /// Clears a selection whose rows were trimmed, left the screen, or changed.
    fn check_selection(&mut self) {
        let Some(selection) = self.selection else {
            return;
        };
        let frame = self.frame();
        let (start, end) = selection.ordered();
        let gone = if frame.alternate {
            end.row >= u64::from(self.size().1)
        } else {
            start.row < frame.oldest_seq
        };
        let changed = self
            .watched
            .iter()
            .any(|(id, row)| self.row(*id).is_some_and(|now| now != row));
        if gone || changed {
            self.clear_selection();
        } else {
            self.watch_selection();
        }
    }

    /// Remembers the selected rows that are still on the live screen.
    fn watch_selection(&mut self) {
        let Some(selection) = self.selection else {
            self.watched.clear();
            return;
        };
        let (start, end) = selection.ordered();
        self.watched
            .retain(|id, _| (start.row..=end.row).contains(id));
        let first = self.frame().first_live();
        let last = first + u64::from(self.size().1.saturating_sub(1));
        for id in start.row.max(first)..=end.row.min(last) {
            if let Some(row) = self.row(id).cloned() {
                self.watched.entry(id).or_insert(row);
            }
        }
    }

    fn frame(&self) -> Frame {
        let empty = Frame {
            oldest_seq: 0,
            next_seq: 0,
            alternate: false,
        };
        self.state.as_ref().map_or(empty, |state| Frame {
            oldest_seq: state.oldest_seq(),
            next_seq: state.next_seq(),
            alternate: state.alternate_screen(),
        })
    }

    /// Screen size as `(cols, rows)`.
    fn size(&self) -> (u32, u32) {
        self.state.as_ref().map_or((0, 0), |state| {
            let size = state.snapshot().size();
            (size.cols(), size.rows())
        })
    }

    /// The row with identity `id`: live, or cached history.
    fn row(&self, id: u64) -> Option<&Row> {
        match id.checked_sub(self.frame().first_live()) {
            Some(index) => {
                let rows = self.state.as_ref()?.snapshot().rows();
                rows.get(usize::try_from(index).ok()?)
            }
            None => self.cache.get(id).map(|cached| &cached.row),
        }
    }

    /// The row with identity `id` and its wrap width.
    fn gathered(&self, id: u64) -> Option<CachedRow> {
        Some(CachedRow {
            row: self.row(id)?.clone(),
            wrap_width: self.wrap_width(id),
        })
    }

    /// The wrap width of row `id`, `0` when it did not wrap or is unknown.
    fn wrap_width(&self, id: u64) -> u32 {
        match id.checked_sub(self.frame().first_live()) {
            Some(index) => {
                let state = self.state.as_ref();
                let row = usize::try_from(index).ok();
                state
                    .zip(row)
                    .map_or(0, |(state, row)| state.wrap_width(row))
            }
            None => self.cache.get(id).map_or(0, |cached| cached.wrap_width),
        }
    }

    /// Current view tree in vocabulary version 1.
    pub fn tree(&self) -> ViewTree {
        let nodes = self.state.as_ref().map(|state| ViewNode {
            key: KEY_TERMINAL.to_owned(),
            parent: None,
            widget: self.widget(state),
        });
        ViewTree {
            vocabulary_version: 1,
            nodes: nodes.into_iter().collect(),
        }
    }

    fn widget(&self, state: &TerminalState) -> Widget {
        let (cols, rows) = self.size();
        let frame = self.frame();
        let top = self.position.top(frame);
        let lines = (top..top + u64::from(rows))
            .map(|id| match self.row(id) {
                Some(row) => render::line_from_row(row, cols),
                // TV-17: blank until its page arrives.
                None => Line { runs: Vec::new() },
            })
            .collect();
        let scrolled_rows = self.position.scrolled_rows(frame);
        let cursor = render::cursor_node(state.snapshot());
        let new_rows = if scrolled_rows == 0 {
            0
        } else {
            self.position.new_rows(frame)
        };
        Widget::TerminalView {
            cols,
            rows,
            lines,
            cursor: TerminalCursor {
                visible: cursor.visible && scrolled_rows == 0,
                ..cursor
            },
            font_size: self.font_size,
            scrolled_rows,
            new_rows,
            selection: self.visible_selection(top),
        }
    }

    fn visible_selection(&self, top: u64) -> Option<CellRange> {
        selection::visible(self.selection?, top, self.size(), |id| self.row(id))
    }
}

/// The font size in `snapshot`, when it is one the view tree allows.
fn font_size_of(snapshot: &[u8]) -> Option<u32> {
    let snapshot = SettingsSnapshot::decode(snapshot).ok()?;
    let SettingValue::Int(size) = snapshot.value(FONT_SIZE)? else {
        return None;
    };
    let size = u32::try_from(*size).ok()?;
    (MIN_TERMINAL_FONT_SIZE..=MAX_TERMINAL_FONT_SIZE)
        .contains(&size)
        .then_some(size)
}

impl Default for ViewerLogic {
    fn default() -> Self {
        Self::new()
    }
}
