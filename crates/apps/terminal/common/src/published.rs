//! The screen last published by the emulator, with the facts that describe it.

use lattice_terminal_emulator::Emulator;
use lattice_terminal_grid::Snapshot;

use crate::state::TerminalState;

/// A published screen and its row facts. A held synchronized update keeps all
/// of them, so row identities always match the shown rows (TV-2).
#[derive(Clone, Debug)]
pub(crate) struct Published {
    pub(crate) snapshot: Snapshot,
    wrapped_rows: String,
    alternate_screen: bool,
    epoch: u64,
    oldest_seq: u64,
    next_seq: u64,
}

impl Published {
    /// Pairs `snapshot` with the emulator facts of this moment.
    pub(crate) fn of(emulator: &Emulator, snapshot: Snapshot) -> Self {
        let meta = emulator.scrollback_meta();
        let wrapped_rows = emulator
            .wrapped_rows()
            .into_iter()
            .map(|wrapped| if wrapped { '1' } else { '0' })
            .collect();
        Self {
            snapshot,
            wrapped_rows,
            alternate_screen: emulator.alternate_screen(),
            epoch: meta.epoch(),
            oldest_seq: meta.oldest_seq(),
            next_seq: meta.next_seq(),
        }
    }

    /// The published screen of a restored state.
    pub(crate) fn restored(state: &TerminalState) -> Self {
        Self {
            snapshot: state.snapshot().clone(),
            wrapped_rows: state.wrapped_rows().to_owned(),
            alternate_screen: state.alternate_screen(),
            epoch: state.epoch(),
            oldest_seq: state.oldest_seq(),
            next_seq: state.next_seq(),
        }
    }

    /// The committed state showing this screen with the live `emulator`
    /// title, mouse mode, and clipboard sequence.
    pub(crate) fn state(&self, emulator: &Emulator) -> Option<TerminalState> {
        TerminalState::try_new(
            self.snapshot.clone(),
            emulator.title().to_owned(),
            emulator.mouse_mode().as_str().to_owned(),
            self.epoch,
            self.oldest_seq,
            self.next_seq,
        )
        .and_then(|state| {
            state.with_screen_flags(
                self.alternate_screen,
                self.wrapped_rows.clone(),
                emulator.clipboard_seq(),
            )
        })
        .ok()
    }
}
