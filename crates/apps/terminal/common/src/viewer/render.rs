//! Maps grid rows, cursor, and colors to view-tree values.

use lattice_terminal_grid::{Color, CursorShape as GridCursorShape, Row, Run as GridRun, Snapshot};
use lattice_view_tree::{
    CursorShape as TreeCursorShape, Line, Run as TreeRun, TerminalCursor, Tone, cells,
};

pub(super) fn cursor_node(snapshot: &Snapshot) -> TerminalCursor {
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

/// One view line of `row`, cut before the first cluster past `cols`. A history
/// row may be wider than the current screen.
pub(super) fn line_from_row(row: &Row, cols: u32) -> Line {
    let mut runs: Vec<TreeRun> = Vec::new();
    let mut room = cols;
    for run in row.runs() {
        let mut mapped = map_run(run);
        let fits = clip(&mut mapped.text, &mut room);
        if mapped.text.is_empty() {
            break;
        }
        if let Some(last) = runs.last_mut()
            && last.tone == mapped.tone
            && last.bg == mapped.bg
            && last.attrs == mapped.attrs
        {
            last.text.push_str(&mapped.text);
        } else {
            runs.push(mapped);
        }
        if !fits {
            break;
        }
    }
    Line { runs }
}

/// Cuts `text` to the remaining `room` in cells; false when something was cut.
fn clip(text: &mut String, room: &mut u32) -> bool {
    let Ok(clusters) = cells(text) else {
        text.clear();
        return false;
    };
    let mut kept = 0;
    for cell in clusters {
        let width = u32::from(cell.width());
        if width > *room {
            text.truncate(kept);
            return false;
        }
        *room -= width;
        kept += cell.text().len();
    }
    true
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
