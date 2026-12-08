//! Writing the allowlist file `worker/decks` (specs/core/01-connectivity.md, rule 13, Files). Sync:
//! the worker-files owner of `latticed` runs it on its own thread.
//!
//! The file is the source of truth; the user may edit it. A write rereads it, records its
//! blake3 hash, merges the change, writes a synced temporary file, and compares the hash
//! again just before the rename. On a change it starts over, so a concurrent hand edit is
//! never lost and a deleted line is never written back. `latticed` is the only writing
//! process (it holds the `worker/` lock); its one owner of [`DecksFile`] serializes the
//! writes (`&mut self`).

use std::path::{Path, PathBuf};

use lattice_files::write_tmp;
use lattice_key::NodeId;

use crate::allowlist::Allowlist;

/// Rounds of reread and merge before a write gives up on a file that keeps changing.
const MERGE_ROUNDS: usize = 8;

/// The allowlist file `worker/decks`. One owner writes it: `&mut self` serializes its writes.
#[derive(Debug)]
pub struct DecksFile {
    path: PathBuf,
}

impl DecksFile {
    /// The allowlist at `path` (`<data dir>/worker/decks`).
    pub fn new(path: PathBuf) -> Self {
        Self { path }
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
    pub fn add(&mut self, deck: NodeId, name: &str) -> std::io::Result<()> {
        self.add_checked(deck, name, || {})
    }

    /// [`DecksFile::add`] with `before_rename` run between the write and the last hash check.
    fn add_checked(
        &mut self,
        deck: NodeId,
        name: &str,
        mut before_rename: impl FnMut(),
    ) -> std::io::Result<()> {
        for _ in 0..MERGE_ROUNDS {
            let base = read_hash(&self.path)?;
            let mut list = Allowlist::parse(&base.0);
            list.add(deck, name);
            // Synced, mode 0600, a unique name; dropped unrenamed, it is removed.
            let tmp = write_tmp(&self.path, list.to_text().as_bytes())?;
            before_rename();
            if read_hash(&self.path)?.1 != base.1 {
                // Someone edited the file meanwhile: merge into the new text instead.
                continue;
            }
            return tmp.commit();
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

    /// Characterization: the sequential half of the old concurrent test, same asserts.
    /// Concurrent adds go through the worker-files owner of `latticed`
    /// (`concurrent_adds_keep_every_deck_and_leave_no_temporary_file` there).
    #[test]
    fn adds_keep_every_deck_and_leave_no_temporary_file() {
        let dir = scratch("adds");
        let mut file = DecksFile::new(dir.join("decks"));
        for seed in 1..=8u8 {
            file.add(id(seed), "deck").unwrap();
        }
        assert_eq!(listed(file.path()).decks().count(), 8);
        no_tmp_left(&dir);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/core/01-connectivity.md, rule 13: a hand edit during a write is merged, not lost.
    #[test]
    fn a_hand_edit_during_a_write_is_merged() {
        let dir = scratch("cas");
        let mut file = DecksFile::new(dir.join("decks"));
        file.add(id(1), "old").unwrap();
        let path = file.path().to_owned();
        let mut edited = false;
        file.add_checked(id(2), "new", || {
            if !edited {
                // The user deletes deck 1 and adds deck 3 by hand meanwhile.
                std::fs::write(&path, format!("{} hand\n", id(3))).unwrap();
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
        let mut file = DecksFile::new(dir.join("gone").join("decks"));
        assert!(file.add(id(1), "deck").is_err());
        assert!(!file.path().exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
