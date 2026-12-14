//! The durable workspace store file of
//! `docs/specs/app_sdk/14-workspace-store.md`: one file in the worker data
//! dir holding the whole `/workspace` tree in the canonical sync-state
//! node encoding, atomically written before any `/workspace` delta
//! (WST-2, WST-3).

use std::io::{self, Read};
use std::path::{Path, PathBuf};

use lattice_sync_owner::MAX_SNAPSHOT_BYTES;
use lattice_sync_state::{Node, decode_node, encode_node};
use lattice_workspace::workspace_registry_v1;
use thiserror::Error;

/// Filename of the workspace store in the worker data dir
/// (`WSPC_STORE_FILE` of WST-1).
pub const WSPC_STORE_FILE: &str = "workspace.bin";

/// Max bytes of the store file (`WSPC_STORE_MAX_BYTES` of WST-8). The
/// owner's bounds check already keeps every committed tree within one
/// snapshot frame, so `MAX_SNAPSHOT_BYTES` holds one workspace tree at
/// the bounds of `14-workspace.md` exactly.
pub const WSPC_STORE_MAX_BYTES: usize = MAX_SNAPSHOT_BYTES;

/// Failure to load the workspace store at start; the worker stops
/// (WST-6).
#[derive(Debug, Error)]
pub enum WorkspaceStoreError {
    /// The store file exists but cannot be read.
    #[error("workspace store {path} unreadable: {source}")]
    Io {
        /// The store file.
        path: PathBuf,
        /// The read failure.
        source: io::Error,
    },
    /// The store file is larger than [`WSPC_STORE_MAX_BYTES`] (WST-8).
    #[error("workspace store exceeds {WSPC_STORE_MAX_BYTES} bytes")]
    TooLarge,
    /// The store file is not a canonical node encoding or fails the
    /// whole-tree validation of `14-workspace.md` (WST-6).
    #[error("workspace store does not decode to a valid workspace tree")]
    Invalid,
}

impl WorkspaceStoreError {
    /// Stable machine-readable code for logs and exit lines.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "workspace_store.io",
            Self::TooLarge => "workspace_store.too_large",
            Self::Invalid => "workspace_store.invalid",
        }
    }
}

/// The worker's workspace store file: writes the post-action tree
/// atomically before its `/workspace` commit publishes (WST-3), so a
/// restarted worker serves the same tree by snapshot (WST-5).
#[derive(Clone, Debug)]
pub struct WorkspaceStore {
    dir: PathBuf,
}

impl WorkspaceStore {
    /// Loads `WSPC_STORE_FILE` from `data_dir`; an absent file is an
    /// empty workspace, so the tree is `None` (WST-7).
    ///
    /// # Errors
    ///
    /// A file that cannot be read, exceeds [`WSPC_STORE_MAX_BYTES`], or
    /// fails to decode into a valid schema-version-1 workspace tree
    /// (WST-6, WST-8); it is never silently discarded.
    pub fn load(data_dir: &Path) -> Result<(Self, Option<Node>), WorkspaceStoreError> {
        let store = Self {
            dir: data_dir.to_path_buf(),
        };
        let path = data_dir.join(WSPC_STORE_FILE);
        let bytes = match read_bounded(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((store, None));
            }
            Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
                return Err(WorkspaceStoreError::TooLarge);
            }
            Err(source) => {
                return Err(WorkspaceStoreError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };
        let tree = decode_node(&bytes, &workspace_registry_v1())
            .map_err(|_| WorkspaceStoreError::Invalid)?;
        Ok((store, Some(tree)))
    }

    /// Atomically writes the post-action tree in the PAIR-18 way (WST-2).
    /// The caller writes before publishing the matching delta, so a
    /// failure here leaves both the store and `/workspace` unchanged
    /// (WST-4).
    pub(crate) fn write(&self, tree: &Node) -> io::Result<()> {
        crate::atomic::write_atomic(&self.dir, WSPC_STORE_FILE, &encode_node(tree))
    }
}

/// Reads at most [`WSPC_STORE_MAX_BYTES`] of `path`; a longer file is
/// `FileTooLarge` and is never read whole (WST-8).
fn read_bounded(path: &Path) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let limit = u64::try_from(WSPC_STORE_MAX_BYTES).unwrap_or(u64::MAX);
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() > WSPC_STORE_MAX_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}
