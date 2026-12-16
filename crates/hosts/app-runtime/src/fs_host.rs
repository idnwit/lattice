//! Worker read-only project filesystem port for the 1.2.0 `fs-read`
//! capability (FS-3, FS-6, FS-11, FS-28, FS-29, FS-31, WH-71 to WH-78).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lattice_app_package::ResourcePrefix;
use lattice_wasm_runtime::{
    DIR_LISTING_MAX_ENTRIES, DirListing, EntryKind, FsEntry, FsError, RelPath, TEXT_READ_MAX_BYTES,
    validate_entry_name,
};

/// Per-instance project filesystem host over the bound project root.
///
/// The root is the canonical `folder` of the bound project record (FS-7,
/// FS-8). An instance without a project binding gets no implicit project
/// and every call fails with `denied` (FS-6). Every call rechecks the
/// declared resource prefixes, root confinement, symlink escapes, denied
/// objects, and root swaps (FS-11, FS-28, FS-29, FS-31, FSR-8).
#[derive(Clone)]
pub struct ProjectFsHost {
    project_root: Option<PathBuf>,
    resources: Vec<ResourcePrefix>,
    denied: Vec<PathBuf>,
}

impl ProjectFsHost {
    /// Builds one host for the bound project root, declared resources, and
    /// canonical denied objects.
    #[must_use]
    pub fn new(
        project_root: Option<PathBuf>,
        resources: Vec<ResourcePrefix>,
        denied: Vec<PathBuf>,
    ) -> Self {
        Self {
            project_root,
            resources,
            denied,
        }
    }

    fn bound_root(&self) -> Result<PathBuf, FsError> {
        let root = self.project_root.as_ref().ok_or(FsError::Denied)?;
        let canonical = root.canonicalize().map_err(|_| FsError::Denied)?;
        if canonical != *root || !canonical.is_dir() || self.is_denied(&canonical) {
            return Err(FsError::Denied);
        }
        Ok(canonical)
    }

    fn is_denied(&self, path: &Path) -> bool {
        self.denied.iter().any(|denied| path.starts_with(denied))
    }

    fn check_resource(&self, path: &RelPath) -> Result<(), FsError> {
        if self.resources.iter().any(|resource| resource.permits(path)) {
            Ok(())
        } else {
            Err(FsError::Denied)
        }
    }

    fn resolve_follow(&self, root: &Path, path: &RelPath) -> Result<PathBuf, FsError> {
        let candidate = root.join(path.as_str());
        if self.is_denied(&candidate) {
            return Err(FsError::Denied);
        }
        match candidate.canonicalize() {
            Ok(resolved) => {
                if !resolved.starts_with(root) || self.is_denied(&resolved) {
                    return Err(FsError::Denied);
                }
                Ok(resolved)
            }
            Err(error) => {
                self.check_existing_ancestor(root, &candidate)?;
                Err(map_io(&error))
            }
        }
    }

    fn check_existing_ancestor(&self, root: &Path, candidate: &Path) -> Result<(), FsError> {
        let mut current = candidate.to_path_buf();
        loop {
            if let Ok(resolved) = current.canonicalize() {
                if !resolved.starts_with(root) || self.is_denied(&resolved) {
                    return Err(FsError::Denied);
                }
                return Ok(());
            }
            if current == root || !current.pop() {
                return Err(FsError::Denied);
            }
        }
    }

    fn read_dir_impl(&self, path: &RelPath) -> Result<DirListing, FsError> {
        let root = self.bound_root()?;
        self.check_resource(path)?;
        let target = self.resolve_follow(&root, path)?;
        let metadata = std::fs::metadata(&target).map_err(|error| map_io(&error))?;
        if !metadata.is_dir() {
            return Err(FsError::Io);
        }
        let read = std::fs::read_dir(&target).map_err(|error| map_io(&error))?;
        let mut entries: BTreeMap<String, FsEntry> = BTreeMap::new();
        let mut truncated = false;
        for entry in read.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if validate_entry_name(&name).is_err() {
                continue;
            }
            let child = target.join(&name);
            if self.is_denied(&child) {
                continue;
            }
            let Ok(metadata) = std::fs::symlink_metadata(&child) else {
                continue;
            };
            let Ok(fs_entry) = entry_from_metadata(&name, &metadata) else {
                continue;
            };
            entries.insert(name, fs_entry);
            if entries.len() > DIR_LISTING_MAX_ENTRIES {
                truncated = true;
                drop(entries.pop_last());
            }
        }
        DirListing::try_new(entries.into_values().collect(), truncated).map_err(|_| FsError::Io)
    }

    fn stat_impl(&self, path: &RelPath) -> Result<FsEntry, FsError> {
        let root = self.bound_root()?;
        self.check_resource(path)?;
        if path.is_root() {
            let metadata = std::fs::symlink_metadata(&root).map_err(|error| map_io(&error))?;
            return entry_from_metadata("", &metadata);
        }
        let (parent_rel, name) = match path.as_str().rsplit_once('/') {
            Some((parent, name)) => (parent, name),
            None => ("", path.as_str()),
        };
        let parent = if parent_rel.is_empty() {
            root.clone()
        } else {
            let parent_path = RelPath::try_new(parent_rel).map_err(|_| FsError::Denied)?;
            self.resolve_follow(&root, &parent_path)?
        };
        let candidate = parent.join(name);
        if !candidate.starts_with(&root) || self.is_denied(&candidate) {
            return Err(FsError::Denied);
        }
        let metadata = std::fs::symlink_metadata(&candidate).map_err(|error| map_io(&error))?;
        entry_from_metadata(name, &metadata)
    }

    fn read_text_impl(&self, path: &RelPath) -> Result<String, FsError> {
        let root = self.bound_root()?;
        self.check_resource(path)?;
        let target = self.resolve_follow(&root, path)?;
        let metadata = std::fs::metadata(&target).map_err(|error| map_io(&error))?;
        if !metadata.is_file() {
            return Err(FsError::Io);
        }
        if metadata.len() > TEXT_READ_MAX_BYTES as u64 {
            return Err(FsError::TooLarge);
        }
        let file = std::fs::File::open(&target).map_err(|error| map_io(&error))?;
        let mut bytes = Vec::new();
        let limit = u64::try_from(TEXT_READ_MAX_BYTES).unwrap_or(u64::MAX);
        file.take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| map_io(&error))?;
        if bytes.len() > TEXT_READ_MAX_BYTES {
            return Err(FsError::TooLarge);
        }
        String::from_utf8(bytes).map_err(|_| FsError::Io)
    }
}

impl ProjectFsHost {
    /// Reads the sorted entries of one project-relative directory.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    pub fn read_dir(&self, path: &RelPath) -> Result<DirListing, FsError> {
        self.read_dir_impl(path)
    }

    /// Reads one path's metadata entry without following a terminal symlink.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    pub fn stat(&self, path: &RelPath) -> Result<FsEntry, FsError> {
        self.stat_impl(path)
    }

    /// Reads one project-relative file as UTF-8 text.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    pub fn read_text(&self, path: &RelPath) -> Result<String, FsError> {
        self.read_text_impl(path)
    }
}

fn map_io(error: &std::io::Error) -> FsError {
    match error.kind() {
        std::io::ErrorKind::NotFound => FsError::NotFound,
        _ => FsError::Io,
    }
}

fn entry_from_metadata(name: &str, metadata: &std::fs::Metadata) -> Result<FsEntry, FsError> {
    let file_type = metadata.file_type();
    let (kind, etag) = if file_type.is_file() {
        (EntryKind::File, Some(etag(metadata)))
    } else if file_type.is_dir() {
        (EntryKind::Dir, None)
    } else if file_type.is_symlink() {
        (EntryKind::Symlink, None)
    } else {
        return Err(FsError::Io);
    };
    FsEntry::try_new(
        name.to_owned(),
        kind,
        metadata.len(),
        mtime_millis(metadata),
        etag,
    )
    .map_err(|_| FsError::Io)
}

fn mtime_millis(metadata: &std::fs::Metadata) -> i64 {
    let Ok(modified) = metadata.modified() else {
        return 0;
    };
    match modified.duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
        Err(error) => {
            let millis = i64::try_from(error.duration().as_millis()).unwrap_or(i64::MAX);
            -millis
        }
    }
}

#[cfg(unix)]
fn etag(metadata: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        metadata.dev(),
        metadata.ino(),
        metadata.len(),
        metadata.mtime(),
        metadata.mtime_nsec(),
        metadata.ctime(),
        metadata.ctime_nsec()
    )
}

#[cfg(not(unix))]
fn etag(metadata: &std::fs::Metadata) -> String {
    let mtime = mtime_millis(metadata);
    format!("0:0:{}:{mtime}:0:{mtime}:0", metadata.len())
}

#[cfg(test)]
mod tests;
