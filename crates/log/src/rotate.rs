//! The active log file and its size-based rotation. Sync; owned by the writer thread.
//!
//! Failure policy (`docs/specs/operations/02-logs.md`, LG-13): a failed write is cut back to
//! the last whole line and its batch is dropped. A failed open after rotation drops lines
//! until a later open succeeds. A failed delete or rename stops rotation for the rest of the
//! process: lines that would pass the bound are dropped, so a persisting fault never deletes
//! one more rotated file per line.

use crate::limits::Limits;
use crate::naming::Component;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Pending bytes that trigger a write before the channel runs empty.
const FLUSH_BYTES: usize = 64 * 1024;

/// Appends lines to `<component>.jsonl` and rotates it before a line would grow it past the
/// size bound.
pub(crate) struct RotatingFile {
    dir: PathBuf,
    component: Component,
    limits: Limits,
    /// The active file; `None` after an open failed, until a later open succeeds.
    file: Option<File>,
    /// Whole lines not yet written.
    pending: Vec<u8>,
    /// Bytes of the active file known to end in a whole line.
    durable: u64,
    /// Set by a failed delete or rename: rotation never runs again in this process.
    rotation_stopped: bool,
    /// Injected failures.
    #[cfg(test)]
    pub(crate) faults: Faults,
}

/// Failures tests inject into the next opens and writes.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct Faults {
    /// Opens of a fresh active file that fail.
    pub(crate) fail_opens: usize,
    /// The next write stores only this many bytes, then fails.
    pub(crate) short_write: Option<usize>,
}

impl RotatingFile {
    /// Opens the active file for append, creating it owner-only if absent (LG-4, LG-17). An
    /// existing file's size counts toward the bound, so a restart continues where the last
    /// process stopped; a torn last line a crash left is cut first, so no object spans lines
    /// (LG-5, LG-21). Never follows a symlink (LG-18). The directory must exist.
    pub(crate) fn open(dir: &Path, component: Component, limits: Limits) -> io::Result<Self> {
        let path = component.path(dir, 0);
        cut_torn_tail(&path)?;
        let (file, durable) = open_active(&path)?;
        Ok(Self {
            dir: dir.to_owned(),
            component,
            limits,
            file: Some(file),
            pending: Vec::new(),
            durable,
            rotation_stopped: false,
            #[cfg(test)]
            faults: Faults::default(),
        })
    }

    /// Queues one whole line, rotating first when it would grow a non-empty file past the
    /// bound. An error means the line was dropped.
    pub(crate) fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        if self.file.is_none() {
            self.reopen()?;
        }
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        let size = self.size();
        if size > 0 && size.saturating_add(len) > self.limits.max_file_bytes {
            if self.rotation_stopped {
                return Err(io::Error::other("log rotation stopped after a failure"));
            }
            self.rotate()?;
        }
        self.pending.extend_from_slice(line);
        if self.pending.len() >= FLUSH_BYTES {
            self.flush()?;
        }
        Ok(())
    }

    /// Writes pending lines. On a failure the file is cut back to its last whole line and
    /// the pending lines are dropped.
    pub(crate) fn flush(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let Some(file) = self.file.as_mut() else {
            self.pending.clear();
            return Err(io::Error::other("log file is not open"));
        };
        let result = write_batch(
            file,
            &self.pending,
            #[cfg(test)]
            self.faults.short_write.take(),
        );
        let written = u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
        self.pending.clear();
        match result {
            Ok(()) => {
                self.durable = self.durable.saturating_add(written);
                Ok(())
            }
            Err(err) => {
                // Cut a partial batch so no torn line stays mid-file (LG-5); if the cut
                // fails too, the next restart's torn-tail cut is the fallback.
                file.set_len(self.durable).ok();
                Err(err)
            }
        }
    }

    fn size(&self) -> u64 {
        let pending = u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
        self.durable.saturating_add(pending)
    }

    /// Deletes the oldest file, shifts the others up one index, and starts a fresh active
    /// file. Touches only this component's own names (`crate::naming`).
    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        if let Err(err) = self.shift() {
            self.rotation_stopped = true;
            return Err(err);
        }
        self.file = None;
        self.reopen()
    }

    /// Deletes index `max_files - 1` and renames each lower index one up, oldest first.
    fn shift(&self) -> io::Result<()> {
        let oldest = self.limits.max_files.saturating_sub(1);
        remove_if_present(&self.path(oldest))?;
        for index in (0..oldest).rev() {
            rename_if_present(&self.path(index), &self.path(index.saturating_add(1)))?;
        }
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        #[cfg(test)]
        if self.faults.fail_opens > 0 {
            self.faults.fail_opens -= 1;
            return Err(io::Error::other("injected open failure"));
        }
        let (file, durable) = open_active(&self.path(0))?;
        self.file = Some(file);
        self.durable = durable;
        Ok(())
    }

    fn path(&self, index: usize) -> PathBuf {
        self.component.path(&self.dir, index)
    }
}

/// Writes one batch of whole lines.
fn write_batch(
    file: &mut File,
    batch: &[u8],
    #[cfg(test)] short_write: Option<usize>,
) -> io::Result<()> {
    #[cfg(test)]
    if let Some(n) = short_write {
        file.write_all(&batch[..n])?;
        return Err(io::Error::other("injected short write"));
    }
    file.write_all(batch)
}

/// Opens `path` for append without following a symlink, creating it owner-only if absent,
/// and returns its current size.
fn open_active(path: &Path) -> io::Result<(File, u64)> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    no_follow_owner_only(&mut options);
    let file = options.open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

#[cfg(unix)]
fn no_follow_owner_only(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt;
    options
        .mode(crate::owner_only::FILE_MODE)
        .custom_flags(libc::O_NOFOLLOW);
}

#[cfg(not(unix))]
fn no_follow_owner_only(_: &mut OpenOptions) {}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn rename_if_present(from: &Path, to: &Path) -> io::Result<()> {
    match fs::rename(from, to) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Bytes read per step while searching backwards for the last LF.
const TAIL_CHUNK: usize = 4096;

/// Truncates an existing file that does not end in LF to just after its last LF. Never
/// follows a symlink.
fn cut_torn_tail(path: &Path) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    no_follow_owner_only(&mut options);
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let mut end = file.metadata()?.len();
    if end == 0 {
        return Ok(());
    }
    let mut chunk = [0_u8; TAIL_CHUNK];
    while end > 0 {
        let step = end.min(TAIL_CHUNK as u64);
        let start = end - step;
        let window = &mut chunk[..usize::try_from(step).unwrap_or(TAIL_CHUNK)];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(window)?;
        if let Some(last_lf) = window.iter().rposition(|&b| b == b'\n') {
            let keep = start + last_lf as u64 + 1;
            return if keep == file.metadata()?.len() {
                Ok(())
            } else {
                file.set_len(keep)
            };
        }
        end = start;
    }
    file.set_len(0)
}
