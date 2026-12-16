//! Worker read-only project filesystem port for the 1.2.0 `fs-read`
//! capability (FS-3, FS-6, FS-11, FS-28, FS-29, FS-31, WH-71 to WH-78).

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use lattice_app_package::ResourcePrefix;
use lattice_wasm_runtime::{
    DIR_LISTING_MAX_ENTRIES, DirListing, EntryKind, FsEntry, FsError, RelPath, TEXT_READ_MAX_BYTES,
    validate_entry_name,
};

/// Maximum followed symlink expansions before a chain is refused (FS-13).
const MAX_SYMLINK_EXPANSIONS: usize = 40;

/// Per-instance project filesystem host over the bound project root.
///
/// The root is the canonical `folder` of the bound project record (FS-7,
/// FS-8). An instance without a project binding gets no implicit project
/// and every call fails with `denied` (FS-6). Every call rechecks the
/// declared resource prefixes on the resolved path, root confinement,
/// symlink chains, dynamic denied objects, and root swaps (FS-11, FS-28,
/// FS-29, FS-31, FSR-8).
#[derive(Clone)]
pub struct ProjectFsHost {
    project_root: Option<PathBuf>,
    resources: Vec<ResourcePrefix>,
    denied: Vec<PathBuf>,
}

/// One call's canonical root and dynamically re-resolved denied objects.
struct CallContext {
    root: PathBuf,
    denied: Vec<PathBuf>,
}

/// One resolved existing or terminal path beneath the project root.
struct ResolvedPath {
    path: PathBuf,
}

/// Outcome of walking one component sequence.
enum WalkOutcome {
    Resolved(ResolvedPath),
    Follow(Vec<String>),
}

impl ProjectFsHost {
    /// Builds one host for the bound project root, declared resources, and
    /// denied-object source paths.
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

    fn denied_now(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for path in &self.denied {
            push_unique(&mut out, path.clone());
            if let Ok(canonical) = path.canonicalize() {
                push_unique(&mut out, canonical);
            }
        }
        out
    }

    fn bound_root(&self, denied: &[PathBuf]) -> Result<PathBuf, FsError> {
        let root = self.project_root.as_ref().ok_or(FsError::Denied)?;
        let canonical = root.canonicalize().map_err(|_| FsError::Denied)?;
        if canonical != *root || !canonical.is_dir() || is_denied(denied, &canonical) {
            return Err(FsError::Denied);
        }
        Ok(canonical)
    }

    fn call_context(&self) -> Result<CallContext, FsError> {
        let denied = self.denied_now();
        let root = self.bound_root(&denied)?;
        Ok(CallContext { root, denied })
    }

    fn check_resource(&self, path: &RelPath) -> Result<(), FsError> {
        if self.resources.iter().any(|resource| resource.permits(path)) {
            Ok(())
        } else {
            Err(FsError::Denied)
        }
    }

    fn resolve_path(
        &self,
        root: &Path,
        denied: &[PathBuf],
        path: &RelPath,
        follow_final: bool,
    ) -> Result<ResolvedPath, FsError> {
        let mut components = path_components(path);
        let mut expansions = 0_usize;
        loop {
            if components.is_empty() {
                let rel = RelPath::root();
                self.check_resource(&rel)?;
                return Ok(ResolvedPath {
                    path: root.to_path_buf(),
                });
            }
            match self.walk_components(root, denied, &components, follow_final)? {
                WalkOutcome::Resolved(resolved) => return Ok(resolved),
                WalkOutcome::Follow(next) => {
                    expansions = expansions.checked_add(1).ok_or(FsError::Denied)?;
                    if expansions > MAX_SYMLINK_EXPANSIONS {
                        return Err(FsError::Denied);
                    }
                    components = next;
                }
            }
        }
    }

    fn walk_components(
        &self,
        root: &Path,
        denied: &[PathBuf],
        components: &[String],
        follow_final: bool,
    ) -> Result<WalkOutcome, FsError> {
        for index in 0..components.len() {
            let prefix = rel_from_components(&components[..=index])?;
            let candidate = root.join(prefix.as_str());
            if is_denied(denied, &candidate) {
                return Err(FsError::Denied);
            }
            let metadata = self.lstat_component(&candidate, components)?;
            let is_symlink = metadata.file_type().is_symlink();
            let is_final = index + 1 == components.len();
            if !is_symlink {
                if is_final {
                    self.check_resource(&prefix)?;
                    return Ok(WalkOutcome::Resolved(ResolvedPath { path: candidate }));
                }
                continue;
            }
            if !follow_final && is_final {
                self.check_resource(&prefix)?;
                return Ok(WalkOutcome::Resolved(ResolvedPath { path: candidate }));
            }
            let next = self.expand_symlink(root, denied, components, index, &candidate)?;
            return Ok(WalkOutcome::Follow(next));
        }
        Err(FsError::Denied)
    }

    fn lstat_component(
        &self,
        candidate: &Path,
        components: &[String],
    ) -> Result<std::fs::Metadata, FsError> {
        match std::fs::symlink_metadata(candidate) {
            Ok(metadata) => Ok(metadata),
            Err(error) => {
                let prospective = rel_from_components(components)?;
                self.check_resource(&prospective)?;
                Err(map_io(&error))
            }
        }
    }

    fn expand_symlink(
        &self,
        root: &Path,
        denied: &[PathBuf],
        components: &[String],
        index: usize,
        candidate: &Path,
    ) -> Result<Vec<String>, FsError> {
        let link = std::fs::read_link(candidate).map_err(|error| map_io(&error))?;
        let target = normalize_link_target(root, &components[..index], &link)?;
        let target_rel = rel_from_components(&target)?;
        self.check_resource(&target_rel)?;
        if is_denied(denied, &root.join(target_rel.as_str())) {
            return Err(FsError::Denied);
        }
        let mut next = target;
        next.extend_from_slice(&components[index + 1..]);
        Ok(next)
    }

    fn read_dir_impl(&self, path: &RelPath) -> Result<DirListing, FsError> {
        self.check_resource(path)?;
        let context = self.call_context()?;
        let target = self.resolve_path(&context.root, &context.denied, path, true)?;
        let metadata = std::fs::metadata(&target.path).map_err(|error| map_io(&error))?;
        if !metadata.is_dir() {
            return Err(FsError::Io);
        }
        let read = std::fs::read_dir(&target.path).map_err(|error| map_io(&error))?;
        let mut entries: BTreeMap<String, FsEntry> = BTreeMap::new();
        let mut truncated = false;
        for entry in read.flatten() {
            let file_name = entry.file_name();
            let Some(name) = listing_entry_name(&file_name) else {
                continue;
            };
            let child = target.path.join(&name);
            if is_denied(&context.denied, &child) {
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
        self.check_resource(path)?;
        let context = self.call_context()?;
        let target = self.resolve_path(&context.root, &context.denied, path, false)?;
        let metadata = std::fs::symlink_metadata(&target.path).map_err(|error| map_io(&error))?;
        let name = if path.is_root() {
            ""
        } else {
            path.as_str().rsplit('/').next().unwrap_or(path.as_str())
        };
        entry_from_metadata(name, &metadata)
    }

    fn read_text_impl(&self, path: &RelPath) -> Result<String, FsError> {
        self.check_resource(path)?;
        let context = self.call_context()?;
        let target = self.resolve_path(&context.root, &context.denied, path, true)?;
        let metadata = std::fs::metadata(&target.path).map_err(|error| map_io(&error))?;
        if !metadata.is_file() {
            return Err(FsError::Io);
        }
        if metadata.len() > TEXT_READ_MAX_BYTES as u64 {
            return Err(FsError::TooLarge);
        }
        let file = std::fs::File::open(&target.path).map_err(|error| map_io(&error))?;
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

fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}

fn is_denied(denied: &[PathBuf], path: &Path) -> bool {
    denied.iter().any(|denied| path.starts_with(denied))
}

fn rel_from_components(components: &[String]) -> Result<RelPath, FsError> {
    let text = components.join("/");
    RelPath::try_new(text).map_err(|_| FsError::Denied)
}

fn normalize_link_target(
    root: &Path,
    base: &[String],
    target: &Path,
) -> Result<Vec<String>, FsError> {
    if target.is_relative() {
        normalize_relative_target(base, target)
    } else {
        normalize_absolute_target(root, target)
    }
}

fn normalize_relative_target(base: &[String], target: &Path) -> Result<Vec<String>, FsError> {
    let mut position = base.to_vec();
    for component in target.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if position.pop().is_none() {
                    return Err(FsError::Denied);
                }
            }
            Component::Normal(name) => {
                position.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
            Component::RootDir | Component::Prefix(_) => return Err(FsError::Denied),
        }
    }
    Ok(position)
}

fn normalize_absolute_target(root: &Path, target: &Path) -> Result<Vec<String>, FsError> {
    let root_parts = root_components(root)?;
    let mut position = Vec::new();
    for component in target.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return Err(FsError::Denied),
            Component::ParentDir => {
                if position.len() <= root_parts.len() {
                    return Err(FsError::Denied);
                }
                drop(position.pop());
            }
            Component::Normal(name) => {
                let name = name.to_str().ok_or(FsError::Denied)?;
                if position.len() < root_parts.len() {
                    let expected = root_parts.get(position.len()).ok_or(FsError::Denied)?;
                    if expected != name {
                        return Err(FsError::Denied);
                    }
                }
                position.push(name.to_owned());
            }
        }
    }
    if position.len() < root_parts.len()
        || !position
            .iter()
            .zip(&root_parts)
            .all(|(left, right)| left == right)
    {
        return Err(FsError::Denied);
    }
    Ok(position[root_parts.len()..].to_vec())
}

fn path_components(path: &RelPath) -> Vec<String> {
    if path.is_root() {
        Vec::new()
    } else {
        path.as_str().split('/').map(str::to_owned).collect()
    }
}

fn root_components(root: &Path) -> Result<Vec<String>, FsError> {
    let mut parts = Vec::new();
    for component in root.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir => return Err(FsError::Denied),
            Component::Normal(name) => {
                parts.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
            Component::Prefix(_) => return Err(FsError::Denied),
        }
    }
    Ok(parts)
}

fn listing_entry_name(name: &OsStr) -> Option<String> {
    let name = name.to_str()?;
    validate_entry_name(name).ok()?;
    Some(name.to_owned())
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
