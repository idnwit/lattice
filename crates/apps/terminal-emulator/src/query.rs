//! Replies to terminal queries and the keyboard protocol sequences (TE-1 to
//! TE-14). Replies are queued in query order and never enter synced state.

use crate::csi::{count_param, first_param};
use crate::csi_private::private_mode_state;
use crate::keyboard::FlagUpdate;
use crate::state::TerminalState;

/// Name reported by `CSI > q`.
const TERMINAL_NAME: &str = "lattice";

// Copies of design tokens, checked against `tokens.json` by `tests/queries.rs`.
/// The `fg/term` token.
const FOREGROUND: [u8; 3] = [0xc9, 0xce, 0xd2];
/// The `bg/0` token.
const BACKGROUND: [u8; 3] = [0x0a, 0x0c, 0x0d];
/// The `accent` token.
const CURSOR: [u8; 3] = [0x5c, 0xc8, 0xe8];

/// Dispatches the query and keyboard sequences told apart by intermediates.
pub(crate) fn dispatch(
    term: &mut TerminalState,
    params: &vte::Params,
    intermediates: &[u8],
    action: char,
) {
    let first = first_param(params, 0);
    match (intermediates, action) {
        (b"=", 'u') => set_flags(term, params),
        (b">", 'u') => term.keyboard_mut().push(first),
        (b"<", 'u') => term.keyboard_mut().pop(count_param(params, 0)),
        (b">", 'q') if first == 0 => {
            term.reply(format!("\x1bP>|{TERMINAL_NAME}\x1b\\").as_bytes());
        }
        (b">", 'c') if first == 0 => term.reply(b"\x1b[>0;0;0c"),
        (b"?$", 'p') => report_private_mode(term, first),
        // No ANSI mode is implemented.
        (b"$", 'p') => term.reply(format!("\x1b[{first};0$y").as_bytes()),
        _ => {}
    }
}

fn set_flags(term: &mut TerminalState, params: &vte::Params) {
    let update = match first_param(params, 1) {
        0 | 1 => FlagUpdate::Replace,
        2 => FlagUpdate::Add,
        3 => FlagUpdate::Remove,
        _ => return,
    };
    term.keyboard_mut().update(first_param(params, 0), update);
}

fn report_private_mode(term: &mut TerminalState, mode: u16) {
    let value = match private_mode_state(term, mode) {
        Some(true) => 1,
        Some(false) => 2,
        None => 0,
    };
    term.reply(format!("\x1b[?{mode};{value}$y").as_bytes());
}

/// Replies to `CSI ? u` with the active flags of the active screen.
pub(crate) fn report_keyboard_flags(term: &mut TerminalState) {
    let bits = term.keyboard().flags().bits();
    term.reply(format!("\x1b[?{bits}u").as_bytes());
}

/// Replies to `CSI 18 t` with the grid size; other window operations are ignored.
pub(crate) fn report_size(term: &mut TerminalState, params: &vte::Params) {
    if first_param(params, 0) != 18 {
        return;
    }
    let grid = term.active_grid();
    let text = format!("\x1b[8;{};{}t", grid.rows(), grid.cols());
    term.reply(text.as_bytes());
}

/// Replies to an `OSC 10`, `11`, or `12` query, ending it like the query.
pub(crate) fn report_color(term: &mut TerminalState, number: &[u8], bell_terminated: bool) {
    let (number, [r, g, b]) = match number {
        b"10" => (10, FOREGROUND),
        b"11" => (11, BACKGROUND),
        b"12" => (12, CURSOR),
        _ => return,
    };
    let end = if bell_terminated { "\x07" } else { "\x1b\\" };
    let text = format!("\x1b]{number};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}");
    term.reply(text.as_bytes());
}
