use std::time::Duration;

use crate::bounds::OSC_RAW_BUF_SIZE;
use crate::control;
use crate::csi;
use crate::error::EmulatorError;
use crate::state::TerminalState;

/// Concrete vte parser type with a fixed bounded OSC buffer.
pub(crate) type VteParser = vte::Parser<OSC_RAW_BUF_SIZE>;

/// Feeds output bytes through the parser into `state` at monotonic time `now`.
pub(crate) fn feed(
    parser: &mut VteParser,
    state: &mut TerminalState,
    bytes: &[u8],
    now: Duration,
) -> Result<(), EmulatorError> {
    let mut performer = Performer {
        term: state,
        now,
        error: None,
    };
    for byte in bytes.iter().copied() {
        parser.advance(&mut performer, &[byte]);
        if performer.error.is_some() {
            break;
        }
    }
    match performer.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

struct Performer<'a> {
    term: &'a mut TerminalState,
    now: Duration,
    error: Option<EmulatorError>,
}

impl Performer<'_> {
    fn record(&mut self, result: Result<(), EmulatorError>) {
        if self.error.is_none()
            && let Err(error) = result
        {
            self.error = Some(error);
        }
    }
}

impl vte::Perform for Performer<'_> {
    fn print(&mut self, c: char) {
        if self.error.is_none() {
            let result = self.term.print(c);
            self.record(result);
        }
    }

    fn execute(&mut self, byte: u8) {
        if self.error.is_none() {
            let result = control::execute(self.term, byte);
            self.record(result);
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if self.error.is_none() && !ignore {
            let result = control::escape(self.term, intermediates, byte);
            self.record(result);
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        if self.error.is_none() {
            control::osc(self.term, params, bell_terminated);
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        ignore: bool,
        action: char,
    ) {
        if self.error.is_none() && !ignore {
            let result = csi::dispatch(self.term, params, intermediates, action, self.now);
            self.record(result);
        }
    }
}
