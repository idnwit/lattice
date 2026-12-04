//! The tree as TOML, `schema = 1` (02-sync.md › Shared UI state, rule 11). Pure: no I/O.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{UiTree, Workspace};

/// The one schema this build reads and writes.
const SCHEMA: u32 = 1;

/// Why the tree file could not be read or written. Never holds the file's bytes.
#[derive(Debug, thiserror::Error)]
pub enum UiFileError {
    /// Reading or writing the file failed.
    #[error("ui tree file: {0}")]
    Io(#[from] std::io::Error),
    /// The file is not TOML of the tree's shape.
    #[error("ui tree file is not valid TOML of the tree")]
    Parse,
    /// The file names a schema this build does not know.
    #[error("ui tree file has schema {0}, expected 1")]
    Schema(u32),
    /// Duplicate or unallocated ids, or a blank name or folder.
    #[error("ui tree file holds an invalid tree")]
    Invalid,
    /// The tree has a value TOML cannot hold (an integer past `i64::MAX`).
    #[error("ui tree cannot be encoded as TOML")]
    Encode,
}

impl UiFileError {
    /// Stable code for logs.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "ui.io",
            Self::Parse => "ui.parse",
            Self::Schema(_) => "ui.schema",
            Self::Invalid => "ui.invalid",
            Self::Encode => "ui.encode",
        }
    }
}

/// Only `schema`, read first so an unknown schema is told apart from a broken file.
#[derive(Deserialize)]
struct Head {
    schema: u32,
}

/// The file's shape at schema 1.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Disk {
    schema: u32,
    version: u64,
    next_id: u64,
    #[serde(rename = "workspace", default)]
    workspaces: Vec<Workspace>,
}

impl UiTree {
    /// The tree as TOML text.
    ///
    /// # Errors
    ///
    /// [`UiFileError::Encode`] for an integer TOML cannot hold.
    pub fn to_toml(&self) -> Result<String, UiFileError> {
        let disk = Disk {
            schema: SCHEMA,
            version: self.version,
            next_id: self.next_id,
            workspaces: self.workspaces.clone(),
        };
        toml::to_string(&disk).map_err(|_| UiFileError::Encode)
    }

    /// The tree in `text`.
    ///
    /// # Errors
    ///
    /// [`UiFileError::Parse`], [`UiFileError::Schema`] or [`UiFileError::Invalid`].
    pub fn from_toml(text: &str) -> Result<Self, UiFileError> {
        let head: Head = toml::from_str(text).map_err(|_| UiFileError::Parse)?;
        if head.schema != SCHEMA {
            return Err(UiFileError::Schema(head.schema));
        }
        let disk: Disk = toml::from_str(text).map_err(|_| UiFileError::Parse)?;
        let tree = Self {
            version: disk.version,
            next_id: disk.next_id,
            workspaces: disk.workspaces,
        };
        if !tree.is_valid() {
            return Err(UiFileError::Invalid);
        }
        Ok(tree)
    }

    /// Every id unique and below `next_id`; no blank name or folder. Layouts are checked
    /// when decoded ([`super::Layout::try_new`]).
    fn is_valid(&self) -> bool {
        let mut ids = BTreeSet::new();
        let mut fresh = |id: u64| id < self.next_id && ids.insert(id);
        let named = |name: &str| !name.trim().is_empty();
        self.workspaces.iter().all(|w| {
            fresh(w.id.0) && named(&w.name) && named(&w.folder) && {
                w.sessions.iter().all(|s| {
                    fresh(s.id.0)
                        && named(&s.name)
                        && s.tabs.iter().all(|t| fresh(t.id.0) && named(&t.name))
                })
            }
        })
    }
}
