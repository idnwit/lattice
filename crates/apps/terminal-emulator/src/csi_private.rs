use std::time::Duration;

use lattice_terminal_grid::MAX_SYNC_UPDATE_HOLD;

use crate::csi::first_param;
use crate::error::EmulatorError;
use crate::grid::Grid;
use crate::modes::{MouseEncoding, MouseMode};
use crate::state::TerminalState;

/// Handles `CSI ? J` and `CSI ? K` selective erase requests.
pub(crate) fn dispatch_private_edit(
    term: &mut TerminalState,
    params: &vte::Params,
    action: char,
) -> Result<(), EmulatorError> {
    let mode = first_param(params, 0);
    let style = term.style;
    match action {
        'J' => {
            if mode == 3 {
                if !term.alternate_active {
                    term.scrollback.clear();
                }
            } else {
                term.active_grid_mut().erase_display(mode, style);
            }
            Ok(())
        }
        'K' => {
            term.active_grid_mut().erase_line(mode, style);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Applies one private mode number for `DECSET` (`enable`) or `DECRST`.
pub(crate) fn apply_private_mode(term: &mut TerminalState, mode: u16, enable: bool, now: Duration) {
    match mode {
        1 => term.modes.application_cursor = enable,
        6 => set_origin_mode(term, enable),
        7 => set_auto_wrap(term, enable),
        9 => term.modes.set_mouse_mode(MouseMode::Press, enable),
        12 => term.modes.cursor_blink = enable,
        25 => term.modes.cursor_visible = enable,
        47 => switch_alternate(term, enable, AlternateStyle::Preserve),
        66 => term.modes.application_keypad = enable,
        67 => term.modes.backspace_sends_bs = enable,
        1000 => term.modes.set_mouse_mode(MouseMode::PressRelease, enable),
        1002 => term.modes.set_mouse_mode(MouseMode::ButtonMotion, enable),
        1003 => term.modes.set_mouse_mode(MouseMode::AnyMotion, enable),
        1005 => term.modes.set_mouse_encoding(MouseEncoding::Utf8, enable),
        1006 => term.modes.set_mouse_encoding(MouseEncoding::Sgr, enable),
        1047 => switch_alternate(term, enable, AlternateStyle::ClearOnExit),
        1048 => {
            term.modes.cursor_save_mode = enable;
            save_restore_cursor(term, enable);
        }
        1049 => switch_alternate(term, enable, AlternateStyle::SaveRestore),
        2004 => term.modes.bracketed_paste = enable,
        2026 => set_sync_update(term, enable, now),
        _ => {}
    }
}

/// Whether private `mode` is set, or `None` when the emulator does not implement
/// it. Lists the modes of [`apply_private_mode`] that change behavior: keypad
/// mode 66 is stored but no key encoding reads it, so it is absent (TE-3).
pub(crate) fn private_mode_state(term: &TerminalState, mode: u16) -> Option<bool> {
    let modes = &term.modes;
    Some(match mode {
        1 => modes.application_cursor,
        6 => modes.origin_mode,
        7 => modes.auto_wrap,
        9 => modes.mouse_mode == MouseMode::Press,
        12 => modes.cursor_blink,
        25 => modes.cursor_visible,
        47 | 1047 | 1049 => term.alternate_active,
        67 => modes.backspace_sends_bs,
        1000 => modes.mouse_mode == MouseMode::PressRelease,
        1002 => modes.mouse_mode == MouseMode::ButtonMotion,
        1003 => modes.mouse_mode == MouseMode::AnyMotion,
        1005 => modes.mouse_encoding == MouseEncoding::Utf8,
        1006 => modes.mouse_encoding == MouseEncoding::Sgr,
        1048 => modes.cursor_save_mode,
        2004 => modes.bracketed_paste,
        2026 => term.sync_update_open,
        _ => return None,
    })
}

fn set_origin_mode(term: &mut TerminalState, enable: bool) {
    term.modes.origin_mode = enable;
    term.active_grid_mut().move_to(0, 0, enable);
}

fn set_auto_wrap(term: &mut TerminalState, enable: bool) {
    term.modes.auto_wrap = enable;
    if !enable {
        term.active_grid_mut().pending_wrap = false;
    }
}

fn save_restore_cursor(term: &mut TerminalState, save: bool) {
    if save {
        let style = term.style;
        term.active_grid_mut().save_cursor(style);
    } else {
        let restored = term.active_grid_mut().restore_cursor();
        if let Some(style) = restored {
            term.style = style;
        }
    }
}

#[derive(Clone, Copy)]
enum AlternateStyle {
    Preserve,
    ClearOnExit,
    SaveRestore,
}

fn switch_alternate(term: &mut TerminalState, enable: bool, style: AlternateStyle) {
    match (enable, style) {
        (true, AlternateStyle::Preserve) => {
            if !term.alternate_active {
                term.alternate_active = true;
            }
        }
        (false, AlternateStyle::Preserve) => term.alternate_active = false,
        (true, AlternateStyle::ClearOnExit) => {
            if !term.alternate_active {
                term.alternate_active = true;
            }
        }
        (false, AlternateStyle::ClearOnExit) => {
            term.alternate_active = false;
            clear_alt(term);
        }
        (true, AlternateStyle::SaveRestore) => enter_1049(term),
        (false, AlternateStyle::SaveRestore) => {
            if term.alternate_active {
                term.alternate_active = false;
                let restored = term.main.restore_cursor();
                if let Some(saved) = restored {
                    term.style = saved;
                }
            }
        }
    }
}

fn enter_1049(term: &mut TerminalState) {
    let cols = term.main.cols();
    let rows = term.main.rows();
    let style = term.style;
    term.main.save_cursor(style);
    term.alt = Grid::new(cols, rows);
    // A program that crashed here must not leave its flags behind (TE-26).
    term.alt_keyboard = Default::default();
    term.alternate_active = true;
}

fn clear_alt(term: &mut TerminalState) {
    let cols = term.main.cols();
    let rows = term.main.rows();
    term.alt = Grid::new(cols, rows);
}

fn set_sync_update(term: &mut TerminalState, enable: bool, now: Duration) {
    if enable {
        if !term.sync_update_open {
            term.sync_update_open = true;
            let deadline = now
                .checked_add(MAX_SYNC_UPDATE_HOLD)
                .unwrap_or(Duration::MAX);
            term.sync_hold_deadline = Some(deadline);
        }
    } else {
        term.sync_update_open = false;
        term.sync_hold_deadline = None;
    }
}
