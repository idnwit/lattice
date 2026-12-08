//! Where the deck keeps its files, and small OS lookups (specs/core/01-connectivity.md, Files).

use std::path::{Path, PathBuf};

use lattice_deck_core::{DeckFiles, WorkerList};
use lattice_files::{DirLock, LockError};

/// Takes the exclusive `flock` on `<data dir>/deck`: one deck GUI per data dir
/// (specs/core/00-system-model.md, rule 2). The caller keeps the returned lock for the life of
/// the process; dropping it frees the dir. `data` overrides the data dir; `None` resolves
/// it as the deck does (`$LATTICE_DATA_DIR`, else the OS data dir).
///
/// # Errors
///
/// `deck.already_running` when another holder has it (another process, or a lock this
/// process still holds); `deck.data_dir` when the dir is unusable (a symlink, another
/// owner, an I/O error).
#[must_use = "the deck dir is free again once the lock drops"]
pub fn hold_deck_dir(data: Option<PathBuf>) -> Result<DirLock, &'static str> {
    let dir = data.or_else(data_dir).ok_or("deck.data_dir")?.join("deck");
    lock(&dir)
}

/// Prepares and locks `dir` as `latticed` does `worker/` (rule 1 step 1), then removes the
/// temporary files a crashed deck left there (specs/core/01-connectivity.md, Files).
fn lock(dir: &Path) -> Result<DirLock, &'static str> {
    let uid = rustix::process::getuid().as_raw();
    let lock = DirLock::acquire(dir, uid).map_err(|e| match e {
        LockError::Locked => "deck.already_running",
        other => {
            tracing::warn!(error = %other, "deck data dir unusable");
            "deck.data_dir"
        }
    })?;
    match lock.remove_stale_tmp(dir) {
        Ok(0) => {}
        Ok(removed) => tracing::info!(removed, "stale temporary files removed"),
        // A leftover only takes one temporary name.
        Err(e) => tracing::warn!(error = %e, "stale temporary files kept"),
    }
    Ok(lock)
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

/// Overrides the data dir (specs/core/01-connectivity.md, Files).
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

    /// specs/core/00-system-model.md, Invariant 6.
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

    /// specs/core/01-connectivity.md, Files: the deck removes crash leftovers once it holds `deck/`.
    #[test]
    fn leftovers_are_removed_when_the_deck_locks_its_dir() {
        let root = std::env::temp_dir().join(format!("lattice-deck-left-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&root));
        let dir = root.join("deck");
        drop(lock(&dir).unwrap());
        std::fs::write(dir.join(".workers.7.0.tmp"), b"x").unwrap();
        std::fs::write(dir.join("workers"), b"").unwrap();
        let _held = lock(&dir).unwrap();
        assert!(!dir.join(".workers.7.0.tmp").exists());
        assert!(dir.join("workers").exists());
        std::fs::remove_dir_all(root).unwrap();
    }
}
