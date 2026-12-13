//! Owner-only, no-symlink checks of the log directory and files
//! (`docs/specs/operations/02-logs.md`, LG-2, LG-17, LG-18).
//!
//! The checks run before opening. Only the owner can write in an owner-only directory, so
//! nobody else can swap a path for a symlink between the check and the open.

use crate::InitError;
use std::fs::{self, DirBuilder, Metadata};
use std::io;
use std::path::Path;

/// Mode of a created log directory.
#[cfg(unix)]
const DIR_MODE: u32 = 0o700;
/// Mode of a created log file.
#[cfg(unix)]
pub(crate) const FILE_MODE: u32 = 0o600;

/// Creates `dir` owner-only when absent; refuses a symlink, a non-directory, or a directory
/// others can access.
pub(crate) fn prepare_dir(dir: &Path) -> Result<(), InitError> {
    let metadata = match fs::symlink_metadata(dir) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let mut builder = DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, DIR_MODE);
            builder.create(dir).map_err(InitError::Io)?;
            fs::symlink_metadata(dir).map_err(InitError::Io)?
        }
        Err(err) => return Err(InitError::Io(err)),
    };
    if metadata.file_type().is_symlink() {
        return Err(InitError::Symlink);
    }
    if !metadata.is_dir() {
        return Err(InitError::Io(io::Error::other(
            "log path is not a directory",
        )));
    }
    check_owner_only(&metadata)
}

/// Refuses an existing `path` that is a symlink or that others can access; an absent path
/// passes, and the writer creates it owner-only.
pub(crate) fn check_file(path: &Path) -> Result<(), InitError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(InitError::Symlink),
        Ok(metadata) => check_owner_only(&metadata),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(InitError::Io(err)),
    }
}

#[cfg(unix)]
fn check_owner_only(metadata: &Metadata) -> Result<(), InitError> {
    use std::os::unix::fs::PermissionsExt;
    if metadata.permissions().mode() & 0o077 == 0 {
        Ok(())
    } else {
        Err(InitError::Permissions)
    }
}

// TBD: owner-only checks on non-Unix platforms; R6 targets Linux and macOS.
#[cfg(not(unix))]
fn check_owner_only(_: &Metadata) -> Result<(), InitError> {
    Ok(())
}
