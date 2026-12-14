//! Local structured logging of the deck (`docs/specs/operations/02-logs.md`):
//! JSON lines under `<data_dir>/logs/lattice-deck.jsonl` (LG-1, LG-2).

use std::path::Path;

use lattice_log::{LOG_DIR_NAME, LogGuard, Stderr};

use crate::error::DeckError;

/// Log file component name: the binary's name (LG-1).
pub(crate) const LOG_COMPONENT: &str = "lattice-deck";

/// Opens the deck log, creating `<data_dir>/logs/` owner-only when absent
/// (LG-2, LG-17). A log directory or active file that cannot be created or
/// opened, is a symbolic link, or is not owner-only at start is `deck.io`
/// (LG-3, LG-18; the `log.*` class stays in the message).
pub(crate) fn init(data_dir: &Path) -> Result<LogGuard, DeckError> {
    lattice_log::init(&data_dir.join(LOG_DIR_NAME), LOG_COMPONENT, Stderr::Off)
        .map_err(|error| DeckError::io(format!("{}: {error}", error.code())))
}
