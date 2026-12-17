//! Anchored, capability-safe path resolution for the asynchronous filesystem
//! provider.

use std::path::{Path, PathBuf};

use lattice_wasm_engine::FsScopePath;
use lattice_wasm_runtime::{FsError, RelPath};
use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, Mode, OFlags, Stat, fstat, open, openat, readlinkat, statat};
use rustix::io::Errno;

use super::meta::{file_type, is_dir, is_symlink, push_unique};
pub(super) use super::meta::{is_denied, map_errno, map_io};
use super::resolve_paths::{normalize_link_target, path_components, root_components};

const MAX_SYMLINK_EXPANSIONS: usize = 40;

/// Device and inode identity of one anchored object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileId {
    dev: u64,
    ino: u64,
}

impl FileId {
    pub(super) const fn new(dev: u64, ino: u64) -> Self {
        Self { dev, ino }
    }
}

/// One opened, canonicalized scope root and its denied object list.
pub(super) struct CallContext {
    pub(super) root: PathBuf,
    pub(super) denied: Vec<PathBuf>,
    pub(super) root_fd: OwnedFd,
    pub(super) root_stat: Stat,
    pub(super) root_components: Vec<String>,
}

impl CallContext {
    pub(super) fn root_is_dir(&self) -> bool {
        is_dir(&self.root_stat)
    }

    pub(super) fn duplicate_root(&self) -> Result<OwnedFd, FsError> {
        self.root_fd.try_clone().map_err(|error| map_io(&error))
    }

    /// Reopens the scope root anchored from `/` with explicit access flags.
    pub(super) fn open_root(&self, flags: OFlags, mode: Mode) -> Result<OwnedFd, FsError> {
        let Some((name, parents)) = self.root_components.split_last() else {
            return Err(FsError::Denied);
        };
        let parent = open_anchored_dir(parents)?;
        let final_flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        openat(&parent, name, final_flags, mode).map_err(map_errno)
    }

    /// Opens the parent directory of the scope root and returns its final
    /// name component.
    pub(super) fn root_parent(&self) -> Result<(OwnedFd, String), FsError> {
        let Some((name, parents)) = self.root_components.split_last() else {
            return Err(FsError::Denied);
        };
        Ok((open_anchored_dir(parents)?, name.clone()))
    }

    pub(super) fn absolute(&self, components: &[String]) -> PathBuf {
        self.root.join(components.join("/"))
    }
}

/// Final resolution result for one confined relative path.
pub(super) enum Resolved {
    Root,
    Entry(Box<ResolvedEntry>),
}

/// One resolved entry below the scope root, anchored on its parent directory.
pub(super) struct ResolvedEntry {
    pub(super) parent_fd: OwnedFd,
    pub(super) components: Vec<String>,
    pub(super) name: String,
    pub(super) exists: bool,
    pub(super) stat: Option<Stat>,
}

impl ResolvedEntry {
    pub(super) fn open_fd(&self, flags: OFlags, mode: Mode) -> Result<OwnedFd, FsError> {
        let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        openat(&self.parent_fd, &self.name, flags, mode).map_err(map_errno)
    }
}

/// Synchronous resolver holding the configured denied object paths.
#[derive(Clone, Debug, Default)]
pub(super) struct FsResolver {
    denied: Vec<PathBuf>,
}

impl FsResolver {
    pub(super) fn new(denied: Vec<PathBuf>) -> Self {
        Self { denied }
    }

    fn denied_now(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for path in &self.denied {
            push_unique(&mut out, path.clone());
            if let Ok(canonical) = std::fs::canonicalize(path) {
                push_unique(&mut out, canonical);
            }
        }
        out
    }

    pub(super) fn context(&self, scope: &FsScopePath) -> Result<CallContext, FsError> {
        let root = scope.root().to_path_buf();
        if !root.is_absolute() {
            return Err(FsError::Denied);
        }
        let denied = self.denied_now();
        if is_denied(&denied, &root) {
            return Err(FsError::Denied);
        }
        let root_components = root_components(&root)?;
        if root_components.is_empty() {
            return Err(FsError::Denied);
        }
        let root_fd = open_root_components(&root_components)?;
        let root_stat = fstat(&root_fd).map_err(map_errno)?;
        let kind = file_type(&root_stat);
        if kind != rustix::fs::FileType::Directory && kind != rustix::fs::FileType::RegularFile {
            return Err(FsError::Denied);
        }
        let canonical = std::fs::canonicalize(&root).map_err(|_| FsError::Denied)?;
        if canonical != root {
            return Err(FsError::Denied);
        }
        Ok(CallContext {
            root,
            denied,
            root_fd,
            root_stat,
            root_components,
        })
    }

    pub(super) fn resolve(
        &self,
        ctx: &CallContext,
        relative: &RelPath,
        follow_final: bool,
        allow_missing_final: bool,
    ) -> Result<Resolved, FsError> {
        let mut components = path_components(relative);
        let mut expansions = 0_usize;
        loop {
            if components.is_empty() {
                return Ok(Resolved::Root);
            }
            match walk_components(ctx, &components, follow_final, allow_missing_final)? {
                Walk::Resolved(entry) => return Ok(Resolved::Entry(Box::new(entry))),
                Walk::Follow(next) => {
                    expansions = expansions.checked_add(1).ok_or(FsError::Denied)?;
                    if expansions > MAX_SYMLINK_EXPANSIONS {
                        return Err(FsError::Denied);
                    }
                    components = next;
                }
            }
        }
    }

    /// Rechecks one open handle's root identity, path confinement, and denied
    /// object state before every handle operation.
    pub(super) fn verify_handle(
        &self,
        scope: &FsScopePath,
        root_id: FileId,
        file_id: FileId,
    ) -> Result<(), FsError> {
        let ctx = self.context(scope)?;
        if !ctx.root_is_dir() {
            if !scope.relative().is_root() {
                return Err(FsError::Denied);
            }
            let id = super::meta::file_id(&ctx.root_stat);
            if id != root_id || id != file_id || is_symlink(&ctx.root_stat) {
                return Err(FsError::Denied);
            }
            return Ok(());
        }
        if super::meta::file_id(&ctx.root_stat) != root_id {
            return Err(FsError::Denied);
        }
        let Resolved::Entry(entry) = self
            .resolve(&ctx, scope.relative(), false, false)
            .map_err(|_| FsError::Denied)?
        else {
            return Err(FsError::Denied);
        };
        if !entry.exists {
            return Err(FsError::Denied);
        }
        let stat = entry.stat.as_ref().ok_or(FsError::Denied)?;
        if super::meta::file_id(stat) != file_id || is_symlink(stat) {
            return Err(FsError::Denied);
        }
        Ok(())
    }
}

enum Walk {
    Resolved(ResolvedEntry),
    Follow(Vec<String>),
}

fn walk_components(
    ctx: &CallContext,
    components: &[String],
    follow_final: bool,
    allow_missing_final: bool,
) -> Result<Walk, FsError> {
    if !ctx.root_is_dir() {
        return Err(FsError::NotFound);
    }
    let mut current = ctx.duplicate_root()?;
    let mut prefix: Vec<String> = Vec::new();
    for (index, name) in components.iter().enumerate() {
        let is_last = index + 1 == components.len();
        let mut candidate_parts = prefix.clone();
        candidate_parts.push(name.clone());
        if is_denied(&ctx.denied, &ctx.absolute(&candidate_parts)) {
            return Err(FsError::Denied);
        }
        let stat = stat_component(&current, name, is_last, allow_missing_final)?;
        let Some(stat) = stat else {
            return Ok(Walk::Resolved(resolved_entry(
                current,
                candidate_parts,
                name,
                false,
                None,
            )));
        };
        if is_symlink(&stat) && !(is_last && !follow_final) {
            let next = follow_symlink(ctx, &current, &prefix, name, &components[index + 1..])?;
            return Ok(Walk::Follow(next));
        }
        if is_last {
            return Ok(Walk::Resolved(resolved_entry(
                current,
                candidate_parts,
                name,
                true,
                Some(stat),
            )));
        }
        if !is_dir(&stat) {
            return Err(FsError::Io);
        }
        current = open_child_dir(&current, name)?;
        prefix.push(name.clone());
    }
    Err(FsError::Io)
}

fn stat_component(
    parent: &OwnedFd,
    name: &str,
    is_last: bool,
    allow_missing_final: bool,
) -> Result<Option<Stat>, FsError> {
    match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => Ok(Some(stat)),
        Err(Errno::NOENT) if is_last && allow_missing_final => Ok(None),
        Err(error) => Err(map_errno(error)),
    }
}

fn resolved_entry(
    parent_fd: OwnedFd,
    components: Vec<String>,
    name: &str,
    exists: bool,
    stat: Option<Stat>,
) -> ResolvedEntry {
    ResolvedEntry {
        parent_fd,
        components,
        name: name.to_owned(),
        exists,
        stat,
    }
}

fn open_child_dir(parent: &OwnedFd, name: &str) -> Result<OwnedFd, FsError> {
    openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(map_errno)
}

fn follow_symlink(
    ctx: &CallContext,
    parent_fd: &OwnedFd,
    prefix: &[String],
    name: &str,
    remaining: &[String],
) -> Result<Vec<String>, FsError> {
    let link = readlinkat(parent_fd, name, Vec::new()).map_err(map_errno)?;
    let text = String::from_utf8(link.into_bytes()).map_err(|_| FsError::Denied)?;
    let target = normalize_link_target(&ctx.root, prefix, Path::new(&text))?;
    if target.is_empty() && !remaining.is_empty() {
        return Err(FsError::Denied);
    }
    if is_denied(&ctx.denied, &ctx.absolute(&target)) {
        return Err(FsError::Denied);
    }
    let mut next = target;
    next.extend_from_slice(remaining);
    Ok(next)
}

fn open_anchored_dir(components: &[String]) -> Result<OwnedFd, FsError> {
    let mut current = open(
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(map_errno)?;
    for name in components {
        current = openat(
            &current,
            name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(map_errno)?;
    }
    Ok(current)
}

fn open_root_components(components: &[String]) -> Result<OwnedFd, FsError> {
    let Some((name, parents)) = components.split_last() else {
        return Err(FsError::Denied);
    };
    let parent = open_anchored_dir(parents)?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    openat(&parent, name, flags, Mode::empty()).map_err(map_errno)
}
