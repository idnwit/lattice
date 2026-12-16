//! 1.2.0 runner read-only filesystem capability types and host calls.

use crate::abi::v1_2::runner_v1_2::lattice::app::fs_host as wit_fs;

pub use crate::abi::v1_2::runner_v1_2::lattice::app::types::{
    DirListing, Entry, EntryKind, FsError,
};

/// Reads the sorted entries of one project-relative directory.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub fn read_dir(path: &str) -> Result<DirListing, FsError> {
    wit_fs::read_dir(path)
}

/// Reads the metadata entry of one project-relative path.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub fn stat(path: &str) -> Result<Entry, FsError> {
    wit_fs::stat(path)
}

/// Reads one project-relative file as UTF-8 text.
///
/// # Errors
///
/// The typed [`FsError`] returned by the host.
pub fn read_text(path: &str) -> Result<String, FsError> {
    wit_fs::read_text(path)
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.kind == other.kind
            && self.size == other.size
            && self.mtime == other.mtime
            && self.etag == other.etag
    }
}

impl Eq for Entry {}

impl PartialEq for DirListing {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries && self.truncated == other.truncated
    }
}

impl Eq for DirListing {}
