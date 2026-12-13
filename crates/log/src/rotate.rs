//! The active log file and its size-based rotation. Sync; owned by the writer thread.

use crate::limits::Limits;
use crate::naming::Component;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Appends lines to `<component>.log` and rotates it before it would pass the size bound.
pub(crate) struct RotatingFile {
    dir: PathBuf,
    component: Component,
    limits: Limits,
    out: BufWriter<File>,
    size: u64,
}

impl RotatingFile {
    /// Opens the active file for append, creating it owner-only if absent (LG-4, LG-17). An
    /// existing file's size counts toward the bound, so a restart continues where the last
    /// process stopped; a torn last line a crash left is cut first, so no object spans lines
    /// (LG-5, LG-21). The directory must exist.
    pub(crate) fn open(dir: &Path, component: Component, limits: Limits) -> io::Result<Self> {
        let path = component.path(dir, 0);
        cut_torn_tail(&path)?;
        let (out, size) = open_active(&path)?;
        Ok(Self {
            dir: dir.to_owned(),
            component,
            limits,
            out,
            size,
        })
    }

    /// Writes one line, rotating first when it would carry a non-empty file past the bound.
    pub(crate) fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if self.size > 0 && self.size.saturating_add(len) > self.limits.max_file_bytes {
            self.rotate()?;
        }
        self.out.write_all(line)?;
        self.size = self.size.saturating_add(len);
        Ok(())
    }

    /// Flushes buffered lines to the file.
    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    /// Deletes the oldest file, shifts the others up one index, and starts a fresh active
    /// file. Touches only this component's own names (`crate::naming`). On an error the
    /// current handle stays in use and the next line retries.
    fn rotate(&mut self) -> io::Result<()> {
        self.out.flush()?;
        let oldest = self.limits.max_files.saturating_sub(1);
        remove_if_present(&self.path(oldest))?;
        for index in (0..oldest).rev() {
            rename_if_present(&self.path(index), &self.path(index.saturating_add(1)))?;
        }
        let (out, size) = open_active(&self.path(0))?;
        self.out = out;
        self.size = size;
        Ok(())
    }

    fn path(&self, index: usize) -> PathBuf {
        self.component.path(&self.dir, index)
    }
}

/// Opens `path` for append, creating it owner-only if absent, and returns its current size.
fn open_active(path: &Path) -> io::Result<(BufWriter<File>, u64)> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, crate::owner_only::FILE_MODE);
    let file = options.open(path)?;
    let size = file.metadata()?.len();
    Ok((BufWriter::new(file), size))
}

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

/// Truncates an existing file that does not end in LF to just after its last LF.
fn cut_torn_tail(path: &Path) -> io::Result<()> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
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
