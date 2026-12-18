use serde::{Deserialize, Serialize};

/// Filesystem entry kind in a directory listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FsEntryKind {
    /// Directory node (`0`, sorted before files/symlinks).
    Dir,
    /// Regular file node.
    File,
    /// Symbolic link node.
    Symlink,
}

/// One validated directory entry returned by [`FsPort::read_dir`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsEntry {
    /// Single segment entry name.
    pub name: String,
    /// Entry kind.
    pub kind: FsEntryKind,
    /// Byte length reported by the worker.
    pub size: u64,
    /// Modified timestamp (seconds since Unix epoch).
    pub mtime: i64,
    /// Optional content etag.
    pub etag: Option<String>,
}

/// One sorted directory listing returned by [`FsPort::read_dir`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsDirListing {
    /// Entries inside the listed directory.
    pub entries: Vec<FsEntry>,
    /// Whether the worker truncated entries at its directory cap.
    pub truncated: bool,
}

/// Typed host failure from reading the project filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FsPortError {
    /// Path does not exist or is not a directory.
    NotFound,
    /// Access denied by worker confinement or capability scope.
    Denied,
    /// Result exceeded host transfer size cap.
    TooLarge,
    /// Underlying filesystem I/O failure.
    Io,
    /// Host returned malformed entry names or an oversized listing.
    InvalidListing,
}

impl FsPortError {
    #[must_use]
    pub(crate) const fn summary(self) -> &'static str {
        match self {
            Self::NotFound => "folder not found",
            Self::Denied => "access denied",
            Self::TooLarge => "folder listing too large",
            Self::Io => "worker read error",
            Self::InvalidListing => "invalid folder listing",
        }
    }
}

/// Read-only filesystem boundary injected into [`crate::RunnerLogic`].
pub trait FsPort {
    /// Lists immediate entries of `path` (`""` for project root).
    ///
    /// # Errors
    ///
    /// Returns [`FsPortError`] when the worker cannot list `path`.
    fn read_dir(&self, path: &str) -> Result<FsDirListing, FsPortError>;
}
