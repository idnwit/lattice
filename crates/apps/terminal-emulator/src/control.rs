use crate::error::EmulatorError;
use crate::grid::Grid;
use crate::modes::Modes;
use crate::query;
use crate::state::TerminalState;

/// Executes one C0 or C1 control byte.
pub(crate) fn execute(term: &mut TerminalState, byte: u8) -> Result<(), EmulatorError> {
    match byte {
        0x08 => term.active_grid_mut().move_left(1),
        0x09 => tab(term),
        0x0a | 0x0b | 0x0c | 0x84 => term.linefeed()?,
        0x0d => term.active_grid_mut().set_col(0),
        0x85 => {
            term.active_grid_mut().set_col(0);
            term.linefeed()?;
        }
        0x8d => term.reverse_index(),
        _ => {}
    }
    Ok(())
}

fn tab(term: &mut TerminalState) {
    let grid = term.active_grid_mut();
    let col = grid.cursor().1;
    let next = col.saturating_div(8).saturating_add(1).saturating_mul(8);
    grid.set_col(next);
}

/// Executes one ESC sequence with its intermediates.
pub(crate) fn escape(
    term: &mut TerminalState,
    intermediates: &[u8],
    byte: u8,
) -> Result<(), EmulatorError> {
    if !intermediates.is_empty() {
        return Ok(());
    }
    match byte {
        b'7' => {
            let style = term.style;
            term.active_grid_mut().save_cursor(style);
        }
        b'8' => {
            let restored = term.active_grid_mut().restore_cursor();
            if let Some(style) = restored {
                term.style = style;
            }
        }
        b'=' => term.modes.application_keypad = true,
        b'>' => term.modes.application_keypad = false,
        b'M' => term.reverse_index(),
        b'c' => full_reset(term),
        b'D' => term.linefeed()?,
        b'E' => {
            term.active_grid_mut().set_col(0);
            term.linefeed()?;
        }
        _ => {}
    }
    Ok(())
}

/// Handles an OSC dispatch: titles for OSC 0 and 2, color queries for 10 to 12.
pub(crate) fn osc(term: &mut TerminalState, params: &[&[u8]], bell_terminated: bool) {
    let Some(first) = params.first() else {
        return;
    };
    if let [number, b"?"] = params {
        query::report_color(term, number, bell_terminated);
    }
    if let [b"52", targets, data] = params {
        term.clipboard.write(targets, data);
    }
    if *first != b"0" && *first != b"2" {
        return;
    }
    let mut raw = Vec::new();
    for (index, part) in params.iter().skip(1).enumerate() {
        if index > 0 {
            raw.push(b';');
        }
        raw.extend_from_slice(part);
    }
    term.set_title_bytes(&raw);
}

fn full_reset(term: &mut TerminalState) {
    let cols = term.active_grid().cols();
    let rows = term.active_grid().rows();
    term.main = Grid::new(cols, rows);
    term.alt = Grid::new(cols, rows);
    term.alternate_active = false;
    term.style = Default::default();
    term.modes = Modes::default();
    term.main_keyboard = Default::default();
    term.alt_keyboard = Default::default();
    term.last_printed = None;
    term.sync_update_open = false;
    term.sync_hold_deadline = None;
}
