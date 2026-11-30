//! Writing the allowlist file `worker/decks` (specs/01-pairing.md, rule 13, Files). Sync:
//! callers run it on a blocking thread.
//!
//! The file is the source of truth; the user may edit it. A write rereads it, records its
//! blake3 hash, merges the change, writes a synced temporary file, and compares the hash
//! again just before the rename. On a change it starts over, so a concurrent hand edit is
//! never lost and a deleted line is never written back. `latticed` is the only writing
//! process (it holds the `worker/` lock); this type serializes its writes.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use lattice_key::NodeId;

use crate::allowlist::Allowlist;

/// Rounds of reread and merge before a write gives up on a file that keeps changing.
const MERGE_ROUNDS: usize = 8;

/// Makes temporary file names unique within this process.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
)]
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// The allowlist file `worker/decks`, and the lock that serializes this process's writes.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
)]
#[derive(Debug, Clone)]
pub struct DecksFile {
    path: PathBuf,
    writes: Arc<Mutex<()>>,
}

impl DecksFile {
    /// The allowlist at `path` (`<data dir>/worker/decks`).
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
    )]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            writes: Arc::new(Mutex::new(())),
        }
    }

    /// The file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Adds `deck` named `name`, or renames it, durably, merged into the file as it is now.
    ///
    /// # Errors
    ///
    /// Any I/O error, or `ErrorKind::Interrupted` when the file changed on every round.
    pub fn add(&self, deck: NodeId, name: &str) -> std::io::Result<()> {
        self.add_checked(deck, name, || {})
    }

    /// [`DecksFile::add`] with `before_rename` run between the write and the last hash check.
    fn add_checked(
        &self,
        deck: NodeId,
        name: &str,
        mut before_rename: impl FnMut(),
    ) -> std::io::Result<()> {
        let _serial = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        for _ in 0..MERGE_ROUNDS {
            let base = read_hash(&self.path)?;
            let mut list = Allowlist::parse(&base.0);
            list.add(deck, name);
            let tmp = write_tmp(&self.path, list.to_text().as_bytes())?;
            before_rename();
            if read_hash(&self.path)?.1 != base.1 {
                // Someone edited the file meanwhile: merge into the new text instead.
                drop(std::fs::remove_file(&tmp));
                continue;
            }
            return rename_synced(&tmp, &self.path);
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "allowlist kept changing during the write",
        ))
    }
}

/// The file text and its blake3 hash. A missing file is empty.
fn read_hash(path: &Path) -> std::io::Result<(String, [u8; 32])> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let hash = *blake3::hash(&bytes).as_bytes();
    Ok((String::from_utf8_lossy(&bytes).into_owned(), hash))
}

/// Writes `bytes` to a fresh, synced temporary file next to `path` (mode 0600).
fn write_tmp(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let tmp = tmp_path(path);
    let written = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()
    })();
    if let Err(e) = written {
        // Best effort: a stale temporary file is harmless, the error is what counts.
        drop(std::fs::remove_file(&tmp));
        return Err(e);
    }
    Ok(tmp)
}

/// Renames `tmp` over `path`, then syncs the dir.
fn rename_synced(tmp: &Path, path: &Path) -> std::io::Result<()> {
    if let Err(e) = std::fs::rename(tmp, path) {
        drop(std::fs::remove_file(tmp));
        return Err(e);
    }
    match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => File::open(dir)?.sync_all(),
        _ => Ok(()),
    }
}

/// `.<name>.<pid>.<n>.tmp` next to `path`.
fn tmp_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_key::{NodeKey, SecretKeyBytes};

    fn id(seed: u8) -> NodeId {
        NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lattice-decks-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn listed(path: &Path) -> Allowlist {
        Allowlist::parse(&std::fs::read_to_string(path).unwrap())
    }

    fn no_tmp_left(dir: &Path) {
        let names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|n| n.ends_with(".tmp")),
            "names={names:?}"
        );
        assert!(
            !names.iter().any(|n| n.ends_with(".lock")),
            "no lock file: {names:?}"
        );
    }

    #[test]
    fn concurrent_adds_keep_every_deck_and_leave_no_temporary_file() {
        let dir = scratch("concurrent");
        let file = DecksFile::new(dir.join("decks"));
        let threads: Vec<_> = (1..=8u8)
            .map(|seed| {
                let file = file.clone();
                std::thread::spawn(move || file.add(id(seed), "deck").unwrap())
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(listed(file.path()).decks().count(), 8);
        no_tmp_left(&dir);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/01-pairing.md, rule 13: a hand edit during a write is merged, not lost.
    #[test]
    fn a_hand_edit_during_a_write_is_merged() {
        let dir = scratch("cas");
        let file = DecksFile::new(dir.join("decks"));
        file.add(id(1), "old").unwrap();
        let mut edited = false;
        file.add_checked(id(2), "new", || {
            if !edited {
                // The user deletes deck 1 and adds deck 3 by hand meanwhile.
                std::fs::write(file.path(), format!("{} hand\n", id(3))).unwrap();
                edited = true;
            }
        })
        .unwrap();
        let list = listed(file.path());
        assert!(
            !list.contains(&id(1)),
            "a deleted line is never written back"
        );
        assert!(list.contains(&id(2)) && list.contains(&id(3)));
        no_tmp_left(&dir);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_write_into_a_missing_dir_fails_and_leaves_nothing() {
        let dir = scratch("missing");
        let file = DecksFile::new(dir.join("gone").join("decks"));
        assert!(file.add(id(1), "deck").is_err());
        assert!(!file.path().exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
