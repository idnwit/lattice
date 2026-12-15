use lattice_input_events::{InputEvent, InputEventRecord};
use lattice_terminal_grid::{Color, CursorShape as GridCursorShape, Run as GridRun, Snapshot};
use lattice_view_tree::{
    CursorShape as TreeCursorShape, Line, Run as TreeRun, TerminalCursor, Tone, ViewNode, ViewTree,
    Widget,
};

use crate::error::TermError;
use crate::rpc::{
    KeyAction, TermKeyRequest, TermMouseRequest, TermPasteRequest, TermResizeRequest,
};
use crate::state::{TerminalState, decode_terminal_state};

/// Root terminal view-node key.
pub const KEY_TERMINAL: &str = "terminal";
/// Default terminal font size in points (ST-35).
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

/// Pure viewer-side terminal rendering and input translation.
pub struct ViewerLogic {
    state: Option<TerminalState>,
    font_size: u32,
}

impl ViewerLogic {
    /// Creates an empty viewer before the first state load.
    pub const fn new() -> Self {
        Self {
            state: None,
            font_size: DEFAULT_FONT_SIZE,
        }
    }

    /// Loads canonical validated terminal state bytes.
    ///
    /// # Errors
    ///
    /// [`TermError::InvalidState`] for malformed or invalid bytes; the
    /// previous state is kept.
    pub fn load(&mut self, bytes: &[u8]) -> Result<(), TermError> {
        let state = decode_terminal_state(bytes)?;
        self.state = Some(state);
        Ok(())
    }

    /// Applies the R9 settings default; no override writer exists yet.
    pub fn settings_changed(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
    }

    /// Current view tree in vocabulary version 1.
    pub fn tree(&self) -> ViewTree {
        let Some(state) = &self.state else {
            return ViewTree {
                vocabulary_version: 1,
                nodes: Vec::new(),
            };
        };
        let snapshot = state.snapshot();
        let size = snapshot.size();
        let lines: Vec<Line> = snapshot.rows().iter().map(line_from_row).collect();
        let cursor = cursor_node(snapshot);
        let widget = Widget::Terminal {
            cols: size.cols(),
            rows: size.rows(),
            lines,
            cursor,
            font_size: self.font_size,
        };
        ViewTree {
            vocabulary_version: 1,
            nodes: vec![ViewNode {
                key: KEY_TERMINAL.to_owned(),
                parent: None,
                widget,
            }],
        }
    }

    /// Translates one decoded input event into zero or more terminal actions.
    pub fn handle(&self, record: &InputEventRecord) -> Vec<ViewerAction> {
        if record.key != KEY_TERMINAL {
            return Vec::new();
        }
        let action = match &record.event {
            InputEvent::Key {
                name,
                shift,
                ctrl,
                alt,
                meta,
            } => Some(ViewerAction {
                method: "key",
                payload: TermKeyRequest::new(
                    name.clone(),
                    KeyAction::Press,
                    *shift,
                    *ctrl,
                    *alt,
                    *meta,
                )
                .encode(),
            }),
            InputEvent::Paste { text } => Some(ViewerAction {
                method: "paste",
                payload: TermPasteRequest::new(text.clone()).encode(),
            }),
            InputEvent::Mouse {
                action,
                button,
                col,
                row,
                shift,
                ctrl,
                alt,
                meta,
            } => Some(ViewerAction {
                method: "mouse",
                payload: TermMouseRequest::new(
                    *action, *button, *col, *row, *shift, *ctrl, *alt, *meta,
                )
                .encode(),
            }),
            InputEvent::Resize { cols, rows } => Some(ViewerAction {
                method: "resize",
                payload: TermResizeRequest::new(*cols, *rows).encode(),
            }),
            InputEvent::Press | InputEvent::Submit { .. } => None,
        };
        action.into_iter().collect()
    }
}

impl Default for ViewerLogic {
    fn default() -> Self {
        Self::new()
    }
}

fn cursor_node(snapshot: &Snapshot) -> TerminalCursor {
    let cursor = snapshot.cursor();
    let shape = match cursor.shape() {
        GridCursorShape::Default => TreeCursorShape::Default,
        GridCursorShape::Block => TreeCursorShape::Block,
        GridCursorShape::Underline => TreeCursorShape::Underline,
        GridCursorShape::Bar => TreeCursorShape::Bar,
    };
    TerminalCursor {
        row: cursor.row(),
        col: cursor.col(),
        visible: cursor.visible(),
        shape,
        blink: cursor.blink(),
    }
}

fn line_from_row(row: &lattice_terminal_grid::Row) -> Line {
    let mut runs: Vec<TreeRun> = Vec::new();
    for run in row.runs() {
        let mapped = map_run(run);
        if let Some(last) = runs.last_mut()
            && last.tone == mapped.tone
            && last.bg == mapped.bg
            && last.attrs == mapped.attrs
        {
            last.text.push_str(&mapped.text);
        } else {
            runs.push(mapped);
        }
    }
    Line { runs }
}

fn map_run(run: &GridRun) -> TreeRun {
    let attrs = run.attrs();
    let inverse = attrs & 0x10 != 0;
    let clean_attrs = attrs & 0x0F;
    let fg_tone = color_tone(run.fg()).unwrap_or(Tone::Term);
    let bg_tone = color_tone(run.bg());
    let (tone, bg) = if inverse {
        let swapped_fg = bg_tone.unwrap_or(Tone::Base);
        let swapped_bg = Some(fg_tone);
        (swapped_fg, swapped_bg)
    } else {
        (fg_tone, bg_tone)
    };
    TreeRun {
        text: run.text().to_owned(),
        tone,
        bg,
        attrs: clean_attrs,
    }
}

fn color_tone(color: Color) -> Option<Tone> {
    match color {
        Color::Default => None,
        Color::Palette(index) if index <= 15 => Some(Tone::Ansi(index)),
        Color::Palette(index) => {
            let (r, g, b) = xterm_palette(index);
            Some(Tone::Rgb { r, g, b })
        }
        Color::Rgb { r, g, b } => Some(Tone::Rgb { r, g, b }),
    }
}

fn xterm_palette(index: u8) -> (u8, u8, u8) {
    if index >= 232 {
        let value = 8 + (index - 232) * 10;
        return (value, value, value);
    }
    let cube = index - 16;
    let levels = [0_u8, 95, 135, 175, 215, 255];
    let red = levels[usize::from(cube / 36) % 6];
    let green = levels[usize::from((cube / 6) % 6) % 6];
    let blue = levels[usize::from(cube % 6) % 6];
    (red, green, blue)
}
