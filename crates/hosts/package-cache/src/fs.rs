//! The filesystem [`PackageStore`]: one file per package in one directory.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use lattice_app_package::PackageId;

use crate::store::{PackageStore, StoreEntry};

/// Temporary-name attempts before a write gives up.
const TEMP_ATTEMPTS: u32 = 16;

/// A [`PackageStore`] over one directory that this store alone owns.
///
/// Each package is one file named by its identifier's text form. A write
/// goes to a dot-prefixed temporary file, is fsynced, renamed over the
/// final name, and the directory is fsynced. A crash leaves either the old
/// state or the whole file, plus at most a temporary file that the next
/// [`crate::PackageCache::open`] removes as foreign.
#[derive(Debug)]
pub struct FsStore {
    directory: PathBuf,
    next_temp: u64,
}

impl FsStore {
    /// Opens the store at `directory`, creating it when missing.
    ///
    /// # Errors
    ///
    /// The filesystem failure of creating the directory.
    pub fn open(directory: impl Into<PathBuf>) -> io::Result<Self> {
        let directory = directory.into();
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            next_temp: 0,
        })
    }

    /// The store directory.
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    fn path_of(&self, entry: &StoreEntry) -> PathBuf {
        match entry {
            StoreEntry::Package(id) => self.directory.join(id.to_string()),
            StoreEntry::Foreign(name) => self.directory.join(name),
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
            let name = item?.file_name().to_string_lossy().into_owned();
            let entry = match PackageId::parse(&name) {
                Ok(id) => StoreEntry::Package(id),
                Err(_) => StoreEntry::Foreign(name),
            };
            entries.push(entry);
        }
        entries.sort();
        Ok(entries)
    }

    fn read(&mut self, id: &PackageId, limit: usize) -> io::Result<Vec<u8>> {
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
        let path = self.path_of(entry);
        match fs::remove_file(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}
