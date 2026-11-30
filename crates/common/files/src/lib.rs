//! Private data dirs: the exclusive dir lock and atomic file writes under it.
//!
//! Owner specs: `docs/specs/11-control-socket.md` › rules 1–2 (one `latticed` per `worker/`
//! dir, one deck per `deck/` dir) and `docs/specs/10-settings.md` › rule 34 (atomic writes).
//! Shared by `latticed`, the `lattice` CLI, the worker host, the deck host and the deck. The only I/O is sync `std` and
//! `flock`: no sockets, no runtime.
//!
//! # Usage
//!
//! ```no_run
//! use std::path::Path;
//! use lattice_files::{DirLock, read_or_empty};
//!
//! let dir = Path::new("/tmp/lattice-example/worker");
//! let lock = DirLock::acquire(dir, 501)?;
//! let file = dir.join("config.toml");
//! let old = read_or_empty(&file)?;
//! lock.write_atomic(&file, &old)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Key items
//!
//! - [`DirLock`]: the exclusive `flock` on a private dir; [`DirLock::write_atomic`] writes
//!   under it.
//! - [`write_atomic`]: temporary file, sync, rename, dir sync. [`write_tmp`] and
//!   [`TmpFile::commit`] split it for a writer that checks the target before the rename.
//! - [`LockError`]: why a dir could not be locked.
//! - [`read_or_empty`]: a missing file reads as empty.

use std::fs::File;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// A data dir could not be locked.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another process holds the lock (for `worker/`: a `latticed` runs, starts, or a CLI
    /// writes; for `deck/`: another deck runs).
    #[error("the dir is locked by another process")]
    Locked,
    /// A symlink, not a dir, or owned by another user.
    #[error("{} is not a private dir of this user", .0.display())]
    Unsafe(PathBuf),
    /// Creating, opening or locking failed.
    #[error("{}: {source}", .path.display())]
    Io {
        /// The dir.
        path: PathBuf,
        /// The OS error.
        source: std::io::Error,
    },
}

/// The exclusive `flock` on a data dir. Released when dropped (or the process ends).
#[derive(Debug)]
pub struct DirLock {
    _dir: File,
}

impl DirLock {
    /// Prepares and locks `dir`: creates it and missing parents with mode 0700 (an existing
    /// dir is fine), refuses a symlink or a dir of another user, then takes the exclusive `flock`
    /// without waiting.
    ///
    /// # Errors
    ///
    /// [`LockError::Locked`] when another process holds it; [`LockError::Unsafe`] and
    /// [`LockError::Io`] otherwise.
    pub fn acquire(dir: &Path, uid: u32) -> Result<Self, LockError> {
        let io = |source| LockError::Io {
            path: dir.to_owned(),
            source,
        };
        // Missing parents (the data dir on a first run) are made private too.
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(io)?;
        let meta = std::fs::symlink_metadata(dir).map_err(io)?;
        if !meta.is_dir() || meta.uid() != uid {
            return Err(LockError::Unsafe(dir.to_owned()));
        }
        // O_NOFOLLOW: a swap to a symlink after the check fails the open.
        use rustix::fs::{Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let file =
            File::from(rustix::fs::open(dir, flags, Mode::empty()).map_err(|e| io(e.into()))?);
        match rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => Ok(Self { _dir: file }),
            Err(rustix::io::Errno::WOULDBLOCK) => Err(LockError::Locked),
            Err(e) => Err(io(e.into())),
        }
    }

    /// Writes `bytes` to `path` atomically under this lock: [`crate::write_atomic`]. Taking
    /// `&self` proves the caller holds the lock.
    ///
    /// # Errors
    ///
    /// As [`crate::write_atomic`]: before the rename the old file stays; a failed dir sync
    /// means the new file may be in place but its durability is not confirmed.
    pub fn write_atomic(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        write_atomic(path, bytes)
    }

    /// Removes the temporary files that crashed writers left in `dir`: names of the form
    /// `.<name>.<pid>.<n>.tmp`, of any pid. Call it right after [`DirLock::acquire`] on a dir
    /// this lock covers: only the lock holder writes there, so no such file is in flight.
    /// A missing `dir` has none. Returns how many were removed.
    ///
    /// # Errors
    ///
    /// `dir` cannot be listed, or a leftover cannot be removed.
    pub fn remove_stale_tmp(&self, dir: &Path) -> std::io::Result<usize> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut removed = 0usize;
        for entry in entries {
            let entry = entry?;
            if is_tmp_name(&entry.file_name().to_string_lossy()) {
                std::fs::remove_file(entry.path())?;
                removed = removed.saturating_add(1);
            }
        }
        Ok(removed)
    }
}

/// True for `.<name>.<pid>.<n>.tmp`: a temporary name of [`write_tmp`].
fn is_tmp_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.').and_then(|r| r.strip_suffix(".tmp")) else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut parts = rest.rsplitn(3, '.');
    let (Some(n), Some(pid), Some(target)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    digits(n) && digits(pid) && !target.is_empty()
}

/// Temporary names tried per write before it fails with `AlreadyExists`. Each name in use
/// belongs to a write in flight or to a crash of a process with this pid.
const TMP_TRIES: u32 = 64;

/// Writes `bytes` to `path` atomically (specs/10-settings.md, rule 34; specs/01-pairing.md,
/// Files): a fresh temporary file in the same dir (mode 0600), synced, renamed over the old
/// file, then the dir synced. [`write_tmp`] then [`TmpFile::commit`].
///
/// # Errors
///
/// The I/O error of any step, and no temporary file is left. Before the rename the old file
/// stays. A failed dir sync comes after the rename: the new file may be in place, but its
/// durability is not confirmed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_tmp(path, bytes)?.commit()
}

/// Writes `bytes` to a fresh, synced temporary file next to `path`, mode 0600. Its name,
/// `.<name>.<pid>.<n>.tmp`, is unique: the file is created exclusively (`O_EXCL`), and a
/// name in use moves on to the next `n`. So writes in flight never share a temporary file,
/// and a leftover of a crash is never reused with its old mode.
///
/// # Errors
///
/// The I/O error of any step (`AlreadyExists` when every name is in use); no temporary
/// file is left.
pub fn write_tmp(path: &Path, bytes: &[u8]) -> std::io::Result<TmpFile> {
    let (tmp, mut file) = create_tmp(path)?;
    // From here on, dropping `tmp` removes the file.
    let tmp = TmpFile {
        tmp,
        target: path.to_owned(),
    };
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(tmp)
}

/// Creates the first free temporary name next to `path`.
fn create_tmp(path: &Path) -> std::io::Result<(PathBuf, File)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let pid = std::process::id();
    for n in 0..TMP_TRIES {
        let tmp = path.with_file_name(format!(".{name}.{pid}.{n}.tmp"));
        let created = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp);
        match created {
            Ok(file) => return Ok((tmp, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "every temporary file name is in use",
    ))
}

/// A synced temporary file next to its target, not yet renamed. Dropped without
/// [`TmpFile::commit`], it is removed and the target stays as it was.
#[derive(Debug)]
#[must_use = "dropping a temporary file removes it; commit it to replace the target"]
pub struct TmpFile {
    tmp: PathBuf,
    target: PathBuf,
}

impl TmpFile {
    /// The temporary file's path.
    pub fn path(&self) -> &Path {
        &self.tmp
    }

    /// Renames the temporary file over the target, then syncs the dir.
    ///
    /// # Errors
    ///
    /// The rename or the dir sync failed. A failed rename leaves the target as it was and
    /// removes the temporary file. A failed dir sync comes after the rename: the target may
    /// already hold the new bytes, but their durability is not confirmed.
    pub fn commit(mut self) -> std::io::Result<()> {
        std::fs::rename(&self.tmp, &self.target)?;
        // Renamed: nothing is left to remove.
        self.tmp = PathBuf::new();
        match self.target.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => File::open(dir)?.sync_all(),
            _ => Ok(()),
        }
    }
}

impl Drop for TmpFile {
    fn drop(&mut self) {
        if !self.tmp.as_os_str().is_empty() {
            // Best effort: a stale temporary file is harmless; the caller's error is what counts.
            drop(std::fs::remove_file(&self.tmp));
        }
    }
}

/// Reads `path`; a missing file reads as empty (it sets nothing).
///
/// # Errors
///
/// Any I/O error other than a missing file.
pub fn read_or_empty(path: &Path) -> std::io::Result<Vec<u8>> {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        other => other,
    }
}

#[cfg(test)]
mod tests;
