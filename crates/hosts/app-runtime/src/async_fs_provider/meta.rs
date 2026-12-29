//! Filesystem metadata conversion from rustix stats.

use std::path::{Path, PathBuf};

use lattice_wasm_runtime::{EntryKind, FsEntry, FsError, FsUsage};
use rustix::fs::{FileType, Stat};
use rustix::io::Errno;

use super::resolve::FileId;

pub(super) fn file_type(stat: &Stat) -> FileType {
    FileType::from_raw_mode(stat.st_mode)
}

pub(super) fn is_dir(stat: &Stat) -> bool {
    file_type(stat) == FileType::Directory
}

pub(super) fn is_symlink(stat: &Stat) -> bool {
    file_type(stat) == FileType::Symlink
}

pub(super) fn is_file(stat: &Stat) -> bool {
    file_type(stat) == FileType::RegularFile
}

/// Requires a regular file: directories are `io` and other non-regular
/// targets are `denied`, matching the open path (FS-40).
pub(super) fn require_regular_file(stat: &Stat) -> Result<(), FsError> {
    if is_dir(stat) {
        Err(FsError::Io)
    } else if is_file(stat) {
        Ok(())
    } else {
        Err(FsError::Denied)
    }
}

#[cfg(target_os = "linux")]
pub(super) fn file_id(stat: &Stat) -> FileId {
    FileId::new(stat.st_dev, stat.st_ino)
}

/// st_dev is a signed 32-bit type on macOS; the bit pattern identifies the
/// file, never the sign.
#[cfg(not(target_os = "linux"))]
pub(super) fn file_id(stat: &Stat) -> FileId {
    FileId::new(stat.st_dev as u64, stat.st_ino)
}

pub(super) fn size(stat: &Stat) -> u64 {
    u64::try_from(stat.st_size).unwrap_or(0)
}

pub(super) fn entry_from_stat(name: &str, stat: &Stat) -> Result<FsEntry, FsError> {
    let (kind, etag) = if is_file(stat) {
        (EntryKind::File, Some(etag(stat)))
    } else if is_dir(stat) {
        (EntryKind::Dir, None)
    } else if is_symlink(stat) {
        (EntryKind::Symlink, None)
    } else {
        return Err(FsError::Io);
    };
    FsEntry::try_new(name.to_owned(), kind, size(stat), mtime_millis(stat), etag)
        .map_err(|_| FsError::Io)
}

pub(super) fn mtime_millis(stat: &Stat) -> i64 {
    // st_mtime_nsec matches i64 on some platforms; widening through i128
    // keeps the conversion real everywhere.
    let nsec = i64::try_from(stat.st_mtime_nsec as i128).unwrap_or(0) / 1_000_000;
    stat.st_mtime.saturating_mul(1000).saturating_add(nsec)
}

pub(super) fn etag(stat: &Stat) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        stat.st_dev,
        stat.st_ino,
        stat.st_size,
        stat.st_mtime,
        stat.st_mtime_nsec,
        stat.st_ctime,
        stat.st_ctime_nsec
    )
}

pub(super) fn usage_from_counts(
    blocks: u64,
    free_blocks: u64,
    fragment_size: u64,
) -> Result<FsUsage, FsError> {
    let total = blocks.checked_mul(fragment_size).ok_or(FsError::Io)?;
    let used_blocks = blocks.checked_sub(free_blocks).ok_or(FsError::Io)?;
    let used = used_blocks.checked_mul(fragment_size).ok_or(FsError::Io)?;
    Ok(FsUsage::new(total, used))
}

pub(super) fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}

pub(super) fn is_denied(denied: &[PathBuf], path: &Path) -> bool {
    denied.iter().any(|denied| path.starts_with(denied))
}

pub(super) fn map_errno(error: Errno) -> FsError {
    if error == Errno::LOOP {
        return FsError::Denied;
    }
    map_io(&std::io::Error::from(error))
}

pub(super) fn map_io(error: &std::io::Error) -> FsError {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => FsError::NotFound,
        ErrorKind::AlreadyExists => FsError::Exists,
        ErrorKind::DirectoryNotEmpty => FsError::NotEmpty,
        ErrorKind::PermissionDenied => FsError::Denied,
        _ => FsError::Io,
    }
}
