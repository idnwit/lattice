//! The tree on disk: `worker/workspaces.toml` (02-sync.md › Shared UI state, rules 3 and 11).
//! Sync file I/O: its one owner runs it off the async workers, like `worker/decks`. `latticed`
//! is the only writing process: it holds the `worker/` lock (mode 0700, exclusive `flock`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use lattice_app::InstanceId;
use lattice_files::{read_or_empty, write_atomic};

use super::{Action, Created, UiError, UiFileError, UiTree};

/// The tree's file name in `worker/`.
pub const UI_TREE_FILE: &str = "workspaces.toml";

/// Why an action did not land: refused, or applied but not saved. Either way the tree and
/// the file stay as they were.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The tree refused the action.
    #[error(transparent)]
    Refused(#[from] UiError),
    /// The new tree could not be written.
    #[error(transparent)]
    File(#[from] UiFileError),
}

impl StoreError {
    /// Stable code for the wire and logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Refused(e) => e.code(),
            Self::File(e) => e.code(),
        }
    }
}

/// The tree and its file. One owner reaches it through `&mut self`, so writes are serialized.
#[derive(Debug)]
pub struct UiStore {
    path: PathBuf,
    tree: UiTree,
}

impl UiStore {
    /// Restores the tree from `path` (`<data dir>/worker/workspaces.toml`). A missing file is
    /// an empty tree.
    ///
    /// # Errors
    ///
    /// [`UiFileError`]: the file cannot be read, is not the tree's TOML, names another
    /// schema, or holds an invalid tree.
    pub fn open(path: PathBuf) -> Result<Self, UiFileError> {
        let bytes = read_or_empty(&path)?;
        let tree = if bytes.is_empty() {
            UiTree::default()
        } else {
            let text = std::str::from_utf8(&bytes).map_err(|_| UiFileError::Parse)?;
            UiTree::from_toml(text)?
        };
        Ok(Self { path, tree })
    }

    /// The file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The tree now.
    pub fn tree(&self) -> &UiTree {
        &self.tree
    }

    /// Applies `action` ([`UiTree::apply`]) and writes the new tree atomically: a synced
    /// temporary file (mode 0600) renamed over the old one. The tree changes only once the
    /// file holds it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Refused`] or [`StoreError::File`]; the tree and the file stay as they were
    /// (a failed dir sync after the rename aside: the file may already hold the new tree).
    pub fn apply(
        &mut self,
        action: Action,
        instances: &BTreeSet<InstanceId>,
    ) -> Result<Option<Created>, StoreError> {
        let mut next = self.tree.clone();
        let created = next.apply(action, instances)?;
        write_atomic(&self.path, next.to_toml()?.as_bytes()).map_err(UiFileError::Io)?;
        self.tree = next;
        Ok(created)
    }
}

#[cfg(test)]
mod tests;
