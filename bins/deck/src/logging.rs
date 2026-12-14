//! Local structured logging of the deck (`docs/specs/operations/02-logs.md`):
//! JSON lines under `<data_dir>/logs/lattice-deck.jsonl` (LG-1, LG-2).
//!
//! Rotation, retention, LG-13 write-failure handling, and guard flushing are
//! owned by `lattice-log` and proven by `crates/log/src/tests.rs` and
//! `crates/log/src/init_tests.rs`.

use std::path::Path;

use lattice_log::{LOG_DIR_NAME, LogGuard, Stderr};

use crate::error::DeckError;

/// Log file component name: the binary's name (LG-1).
pub(crate) const LOG_COMPONENT: &str = "lattice-deck";

/// Opens the deck log, creating `<data_dir>/logs/` owner-only when absent
/// (LG-2, LG-17). A log directory or owned log file that cannot be created or
/// opened, is a symbolic link, or is not owner-only at start is `deck.io`
/// (LG-3, LG-18, DK-8; the `log.*` class stays in the message).
pub(crate) fn init(data_dir: &Path) -> Result<LogGuard, DeckError> {
    lattice_log::init(&data_dir.join(LOG_DIR_NAME), LOG_COMPONENT, Stderr::Off)
        .map_err(|error| DeckError::io(format!("{}: {error}", error.code())))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const CHILD_DIR_ENV: &str = "LATTICE_DECK_LOG_CHILD_DIR";

    #[test]
    fn log_guard_child_flushes_to_the_deck_log() {
        let Ok(dir) = std::env::var(CHILD_DIR_ENV) else {
            return;
        };
        let guard = init(Path::new(&dir)).expect("deck log opens");
        tracing::info!(marker = "guard-flush", "deck guard flush child");
        drop(guard);
    }

    #[test]
    fn a_successful_guard_drop_flushes_the_deck_log_to_disk() {
        let dir = tempfile::tempdir().expect("temp dir");
        let exe = std::env::current_exe().expect("test binary");
        let status = std::process::Command::new(exe)
            .arg("log_guard_child_flushes_to_the_deck_log")
            .env(CHILD_DIR_ENV, dir.path())
            .status()
            .expect("child test runs");
        assert!(status.success(), "case=child-exit");
        let log = dir
            .path()
            .join(lattice_log::LOG_DIR_NAME)
            .join("lattice-deck.jsonl");
        let text = std::fs::read_to_string(&log).expect("deck log file");
        assert!(text.contains("deck guard flush child"), "case=flushed");
    }
}
