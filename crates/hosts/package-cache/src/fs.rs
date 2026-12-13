//! The filesystem [`PackageStore`]: one file per package in one directory.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use lattice_app_package::PackageId;

use crate::error::CacheError;
use crate::store::{PackageStore, StoreEntry};

/// Temporary-name attempts before a write gives up.
const TEMP_ATTEMPTS: u32 = 16;

/// The cache marker file name (PP-54).
const MARKER_FILE: &str = ".lattice-package-cache";

/// The name a marker is written under before it is linked into place.
const MARKER_TEMP: &str = ".lattice-package-cache.tmp";

/// The cache marker content: the format version of this layout.
const MARKER_CONTENT: &[u8] = b"lattice-package-cache 1\n";

/// A [`PackageStore`] over one directory that this store alone owns.
///
/// Each package is one file named by its identifier's text form. A write
/// goes to a dot-prefixed temporary file, is fsynced, renamed over the
/// final name, and the directory is fsynced. A crash leaves either the old
/// state or the whole file, plus at most a temporary file that the next
/// [`crate::PackageCache::open`] removes. The store holds an exclusive lock
/// on its marker file until it drops (PP-55).
#[derive(Debug)]
pub struct FsStore {
    directory: PathBuf,
    next_temp: u64,
    _marker: File,
}

impl FsStore {
    /// Opens the store at `directory`, creating it when missing.
    ///
    /// A missing or empty directory gets the cache marker. A directory with
    /// the marker opens; any other directory is refused (PP-54).
    ///
    /// # Errors
    ///
    /// - [`CacheError::NotCacheDirectory`] for a non-empty unmarked
    ///   directory, untouched.
    /// - [`CacheError::UnsupportedFormat`] for an unknown marker.
    /// - [`CacheError::Locked`] while another store owns the directory.
    /// - [`CacheError::Storage`] for filesystem failures.
    pub fn open(directory: impl Into<PathBuf>) -> Result<Self, CacheError> {
        let directory = directory.into();
        fs::create_dir_all(&directory).map_err(CacheError::Storage)?;
        let path = directory.join(MARKER_FILE);
        let marker = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(marker) => marker,
            Err(error) if error.kind() == io::ErrorKind::NotFound => create_marker(&directory)?,
            Err(error) => return Err(CacheError::Storage(error)),
        };
        match marker.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(CacheError::Locked),
            Err(TryLockError::Error(error)) => return Err(CacheError::Storage(error)),
        }
        check_marker(&marker)?;
        Ok(Self {
            directory,
            next_temp: 0,
            _marker: marker,
        })
    }

    /// The store directory.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    fn path_of(&self, entry: &StoreEntry) -> PathBuf {
        match entry {
            StoreEntry::Package(id) => self.directory.join(id.to_string()),
            StoreEntry::Temp(name) | StoreEntry::Foreign(name) => self.directory.join(name),
        }
    }

    fn create_temp(&mut self, id: &PackageId) -> io::Result<(PathBuf, File)> {
        let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
        for _ in 0..TEMP_ATTEMPTS {
            let name = format!(".{id}.tmp.{}.{}", std::process::id(), self.next_temp);
            self.next_temp = self.next_temp.wrapping_add(1);
            let path = self.directory.join(name);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => return Ok((path, file)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = error,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }
}

impl PackageStore for FsStore {
    fn list(&mut self) -> io::Result<Vec<StoreEntry>> {
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.directory)? {
            let item = item?;
            if item.file_name() == MARKER_FILE {
                continue;
            }
            let regular = fs::symlink_metadata(item.path())?.file_type().is_file();
            entries.push(classify(&item.file_name(), regular));
        }
        entries.sort();
        Ok(entries)
    }

    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
        // `open` follows a symlink swapped in after `list`; the directory
        // lock makes that another owner's misuse, and the hash check still
        // refuses foreign bytes.
        let file = File::open(self.path_of(&StoreEntry::Package(*id)))?;
        let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
        let mut bytes = Vec::new();
        file.take(cap).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn write(&mut self, id: &PackageId, bytes: &[u8]) -> io::Result<()> {
        let (temp, mut file) = self.create_temp(id)?;
        let written = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&temp, self.path_of(&StoreEntry::Package(*id))));
        drop(file);
        if let Err(error) = written {
            // The temporary file is foreign to the cache; a failed removal
            // leaves it for the next open to discard.
            let _ignored = fs::remove_file(&temp);
            return Err(error);
        }
        File::open(&self.directory)?.sync_all()
    }

    fn remove(&mut self, entry: &StoreEntry) -> io::Result<()> {
        if matches!(entry, StoreEntry::Foreign(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "foreign items are never removed",
            ));
        }
        let path = self.path_of(entry);
        match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

/// Marks an empty directory as a cache; refuses any other (PP-54).
///
/// The marker is written and fsynced under [`MARKER_TEMP`], then
/// hard-linked to its final name, which never replaces an existing marker.
/// A leftover [`MARKER_TEMP`] from a crashed creation does not count as
/// content.
fn create_marker(directory: &Path) -> Result<File, CacheError> {
    for item in fs::read_dir(directory).map_err(CacheError::Storage)? {
        if item.map_err(CacheError::Storage)?.file_name() != MARKER_TEMP {
            return Err(CacheError::NotCacheDirectory);
        }
    }
    let temp = directory.join(MARKER_TEMP);
    let path = directory.join(MARKER_FILE);
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(MARKER_CONTENT)
                .and_then(|()| file.sync_all())
        });
    written.map_err(CacheError::Storage)?;
    match fs::hard_link(&temp, &path) {
        // A concurrent opener created the marker first; check_marker
        // decides on its content.
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
            return Err(CacheError::Storage(error));
        }
        _ => {}
    }
    fs::remove_file(&temp)
        .and_then(|()| File::open(directory)?.sync_all())
        .map_err(CacheError::Storage)?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(CacheError::Storage)
}

/// Requires the marker to hold exactly [`MARKER_CONTENT`].
fn check_marker(marker: &File) -> Result<(), CacheError> {
    let mut content = Vec::new();
    let cap = u64::try_from(MARKER_CONTENT.len())
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut reader = marker;
    io::Seek::rewind(&mut reader).map_err(CacheError::Storage)?;
    reader
        .take(cap)
        .read_to_end(&mut content)
        .map_err(CacheError::Storage)?;
    if content != MARKER_CONTENT {
        return Err(CacheError::UnsupportedFormat);
    }
    Ok(())
}

/// Names one directory item: only regular files with UTF-8 names can be
/// the cache's (PP-56).
fn classify(name: &OsStr, regular: bool) -> StoreEntry {
    let Some(text) = name.to_str().filter(|_| regular) else {
        return StoreEntry::Foreign(name.to_string_lossy().into_owned());
    };
    if let Ok(id) = PackageId::parse(text) {
        return StoreEntry::Package(id);
    }
    if text == MARKER_TEMP || is_temp_name(text) {
        return StoreEntry::Temp(text.to_owned());
    }
    StoreEntry::Foreign(text.to_owned())
}

/// Whether `name` is `.<package id>.tmp.<pid>.<n>`, as `create_temp` writes.
fn is_temp_name(name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let Some((id, rest)) = name
        .strip_prefix('.')
        .and_then(|name| name.split_once(".tmp."))
    else {
        return false;
    };
    let Some((pid, counter)) = rest.split_once('.') else {
        return false;
    };
    PackageId::parse(id).is_ok() && digits(pid) && digits(counter)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn only_regular_utf8_files_can_be_the_caches() {
        let id = PackageId::parse(ID).expect("id");
        assert_eq!(classify(OsStr::new(ID), true), StoreEntry::Package(id));
        assert!(matches!(
            classify(OsStr::new(ID), false),
            StoreEntry::Foreign(_)
        ));
        let temp = format!(".{ID}.tmp.12.3");
        assert_eq!(
            classify(OsStr::new(&temp), true),
            StoreEntry::Temp(temp.clone())
        );
        assert!(matches!(
            classify(OsStr::new(&temp), false),
            StoreEntry::Foreign(_)
        ));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            assert!(matches!(
                classify(OsStr::from_bytes(b"bad\xffname"), true),
                StoreEntry::Foreign(_)
            ));
        }
    }

    #[test]
    fn temp_names_match_only_the_written_shape() {
        for (name, want) in [
            (format!(".{ID}.tmp.1.0"), true),
            (format!("{ID}.tmp.1.0"), false),
            (format!(".{ID}.tmp.1."), false),
            (format!(".{ID}.tmp.x.0"), false),
            (format!(".{ID}.tmp.1.0.1"), false),
            (".bashrc".to_owned(), false),
        ] {
            assert_eq!(is_temp_name(&name), want, "case={name}");
        }
    }
}
