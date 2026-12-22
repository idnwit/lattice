use std::time::Duration;

use crate::csi_private::{apply_private_mode, dispatch_private_edit};
use crate::error::EmulatorError;
use crate::query;
use crate::state::TerminalState;
use crate::style::apply_sgr;

/// Dispatches one CSI sequence with its intermediates and final action.
pub(crate) fn dispatch(
    term: &mut TerminalState,
    params: &vte::Params,
    intermediates: &[u8],
    action: char,
    now: Duration,
) -> Result<(), EmulatorError> {
    match intermediates {
        [] => dispatch_plain(term, params, action),
        [b'?'] => match action {
            'h' => {
                dispatch_modes(term, params, true, now);
                Ok(())
            }
            'l' => {
                dispatch_modes(term, params, false, now);
                Ok(())
            }
            'u' => {
                query::report_keyboard_flags(term);
                Ok(())
            }
            _ => dispatch_private_edit(term, params, action),
        },
        [b' '] if action == 'q' => {
            term.modes.set_cursor_style(first_param(params, 0));
            Ok(())
        }
        _ => {
            query::dispatch(term, params, intermediates, action);
            Ok(())
        }
    }
}

fn dispatch_modes(term: &mut TerminalState, params: &vte::Params, enable: bool, now: Duration) {
    for param in params.iter() {
        let mode = param.first().copied().unwrap_or(0);
        apply_private_mode(term, mode, enable, now);
    }
}

fn dispatch_plain(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    match action {
        'A'..='F' | 'G' | '`' | 'H' | 'f' | 'd' => handle_cursor(term, params, action),
        'J' | 'K' | 'X' | 'P' | '@' | 'L' | 'M' => handle_edit(term, params, action),
        'S' | 'T' => handle_scroll(term, params, action),
        'm' => {
            apply_sgr(&mut term.style, params);
            Ok(())
        }
        'r' => handle_scroll_region(term, params),
        'n' | 'c' => handle_report(term, params, action),
        'b' => handle_repeat(term, params),
        't' => {
            query::report_size(term, params);
            Ok(())
        }
        _ => Ok(()),
    }
}

fn handle_cursor(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    let origin = term.modes.origin_mode;
    let grid = term.active_grid_mut();
    match action {
        'A' => grid.move_up(count_param(params, 0), origin),
        'B' => grid.move_down(count_param(params, 0), origin),
        'C' => grid.move_right(count_param(params, 0)),
        'D' => grid.move_left(count_param(params, 0)),
        'E' => {
            grid.set_col(0);
            grid.move_down(count_param(params, 0), origin);
        }
        'F' => {
            grid.set_col(0);
            grid.move_up(count_param(params, 0), origin);
        }
        'G' | '`' => grid.set_col(count_param(params, 0).saturating_sub(1)),
        'd' => grid.move_row_abs(count_param(params, 0).saturating_sub(1), origin),
        'H' | 'f' => {
            let row = position_index(params, 0, 1);
            let col = position_index(params, 1, 1);
            grid.move_to(row, col, origin);
        }
        _ => {}
    }
    Ok(())
}

fn handle_edit(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    let style = term.style;
    let count = count_param(params, 0);
    let mode = first_param(params, 0);
    match action {
        'J' if mode == 3 => {
            if !term.alternate_active {
                term.scrollback.clear();
            }
        }
        'J' => term.active_grid_mut().erase_display(mode, style),
        'K' => term.active_grid_mut().erase_line(mode, style),
        'X' => term.active_grid_mut().erase_cells(count, style),
        'P' => term.active_grid_mut().delete_cells(count, style),
        '@' => term.active_grid_mut().insert_cells(count, style),
        'L' => term.active_grid_mut().insert_lines(count, style),
        'M' => term.active_grid_mut().delete_lines(count, style),
        _ => {}
    }
    Ok(())
}

fn handle_scroll(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    let count = count_param(params, 0);
    let (top, bottom) = {
        let grid = term.active_grid();
        (grid.scroll_top, grid.scroll_bottom)
    };
    if action == 'S' {
        term.scroll_region_up(top, bottom, count)
    } else {
        term.scroll_region_down(top, bottom, count);
        Ok(())
    }
}

fn handle_scroll_region(
    term: &mut TerminalState,
    params: &vte::Params,
) -> Result<(), EmulatorError> {
    let rows = term.rows();
    let default_bottom = u16::try_from(rows).unwrap_or(u16::MAX);
    let top = position_index(params, 0, 1);
    let bottom = position_index(params, 1, default_bottom);
    term.active_grid_mut().set_scroll_region(top, bottom);
    Ok(())
}

fn handle_report(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    if action == 'c' {
        if first_param(params, 0) == 0 {
            term.reply(b"\x1b[?6c");
        }
        return Ok(());
    }
    match first_param(params, 0) {
        5 => term.reply(b"\x1b[0n"),
        6 => {
            let (row, col) = term.active_grid().cursor();
            let text = format!("\x1b[{};{}R", row.saturating_add(1), col.saturating_add(1));
            term.reply(text.as_bytes());
        }
        _ => {}
    }
    Ok(())
}

fn handle_repeat(term: &mut TerminalState, params: &vte::Params) -> Result<(), EmulatorError> {
    let Some(scalar) = term.last_printed else {
        return Ok(());
    };
    let count = count_param(params, 0).min(4096);
    for _ in 0..count {
        term.print(scalar)?;
    }
    Ok(())
}

/// First subparameter of parameter `index`, or zero when missing.
pub(crate) fn first_param(params: &vte::Params, index: usize) -> u16 {
    params
        .iter()
        .nth(index)
        .and_then(|item| item.first().copied())
        .unwrap_or(0)
}

/// Positive parameter count with zero and missing defaulting to one.
pub(crate) fn count_param(params: &vte::Params, index: usize) -> usize {
    let value = first_param(params, index);
    if value == 0 { 1 } else { usize::from(value) }
}

fn position_index(params: &vte::Params, index: usize, default: u16) -> usize {
    let value = first_param(params, index);
    let one_based = if value == 0 { default } else { value };
    usize::from(one_based.saturating_sub(1))
}
