//! Where the deck keeps its files, and small OS lookups (specs/01-pairing.md, Files).

use std::path::{Path, PathBuf};

use lattice_control::{DirLock, LockError};
use lattice_deck_core::{DeckFiles, WorkerList};

/// The `deck/` lock, held for the life of the process.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 1 (architecture.md, Lock exceptions)"
)]
static DECK_LOCK: std::sync::OnceLock<DirLock> = std::sync::OnceLock::new();

/// Takes the exclusive `flock` on `<data dir>/deck` for the life of the process: one deck
/// GUI per data dir (specs/11-control-socket.md, rule 2). `data` overrides the data dir;
/// `None` resolves it as the deck does (`$LATTICE_DATA_DIR`, else the OS data dir).
///
/// # Errors
///
/// `deck.already_running` when another deck holds it (another process, or an earlier call
/// with another `data`); `deck.data_dir` when the dir is unusable (a symlink, another
/// owner, an I/O error).
pub fn hold_deck_dir(data: Option<PathBuf>) -> Result<(), &'static str> {
    let dir = data.or_else(data_dir).ok_or("deck.data_dir")?.join("deck");
    let lock = lock(&dir)?;
    // A second call in one process keeps the first lock.
    drop(DECK_LOCK.set(lock));
    Ok(())
}

/// Prepares and locks `dir` as `latticed` does `worker/` (rule 1 step 1).
fn lock(dir: &Path) -> Result<DirLock, &'static str> {
    let uid = rustix::process::getuid().as_raw();
    DirLock::acquire(dir, uid).map_err(|e| match e {
        LockError::Locked => "deck.already_running",
        other => {
            tracing::warn!(error = %other, "deck data dir unusable");
            "deck.data_dir"
        }
    })
}

/// The saved worker list; empty without a data dir or when it cannot be read.
pub(crate) fn paired_workers(files: Option<&DeckFiles>) -> WorkerList {
    match files.map(DeckFiles::workers) {
        Some(Ok(list)) => list,
        Some(Err(e)) => {
            tracing::warn!(kind = %e.kind(), "worker list unreadable");
            WorkerList::default()
        }
        None => WorkerList::default(),
    }
}

/// Overrides the data dir (specs/01-pairing.md, Files).
const DATA_DIR_ENV: &str = "LATTICE_DATA_DIR";

/// `<data dir>/deck`; `None` when it cannot be made (the deck then runs unpaired).
pub(crate) fn deck_files() -> Option<DeckFiles> {
    let dir = data_dir()?.join("deck");
    match DeckFiles::at(dir) {
        Ok(files) => Some(files),
        Err(e) => {
            tracing::warn!(kind = %e.kind(), "deck data dir unusable");
            None
        }
    }
}

/// `$LATTICE_DATA_DIR`, else the OS data dir. `latticed` and the CLI resolve the same dir.
fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return Some(PathBuf::from(dir));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if cfg!(target_os = "macos") || cfg!(target_os = "ios") {
        return Some(home.join("Library/Application Support/lattice"));
    }
    Some(match std::env::var_os("XDG_DATA_HOME") {
        Some(xdg) => PathBuf::from(xdg).join("lattice"),
        None => home.join(".local/share/lattice"),
    })
}

/// This deck's name, sent in `PairOk`: the host name (`hostname -s`), else `deck`.
pub(crate) fn host_name() -> String {
    std::process::Command::new("hostname")
        .arg("-s")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "deck".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// specs/11-control-socket.md, Invariant 6.
    #[test]
    fn a_second_deck_exits_already_running() {
        let root = std::env::temp_dir().join(format!("lattice-deck-lock-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let dir = root.join("deck");
        let first = lock(&dir).unwrap();
        assert_eq!(lock(&dir).err(), Some("deck.already_running"));
        drop(first);
        assert!(lock(&dir).is_ok(), "free once the first deck exits");
        std::fs::remove_dir_all(root).unwrap();
    }
}
