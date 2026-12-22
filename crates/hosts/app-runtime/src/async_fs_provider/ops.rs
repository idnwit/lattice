//! Read and metadata operations of the anchored async filesystem provider.

use std::collections::BTreeMap;
use std::io::Read;

use lattice_wasm_engine::{AsyncFsFile, FsScopePath};
use lattice_wasm_runtime::{
    DIR_LISTING_MAX_ENTRIES, DirListing, FsEntry, FsError, FsUsage, OpenMode, RelPath,
    TEXT_READ_MAX_BYTES, validate_entry_name,
};
use rustix::fd::{AsFd, OwnedFd};
use rustix::fs::{AtFlags, Dir, Mode, OFlags, fstat, fstatvfs, mkdirat, openat, statat};
use rustix::io::Errno;

use super::handle::TokioFsFile;
use super::meta::{
    entry_from_stat, file_id, is_dir, is_file, is_symlink, require_regular_file, size,
    usage_from_counts,
};
use super::resolve::{
    CallContext, FileId, FsResolver, Resolved, ResolvedEntry, is_denied, map_errno,
};

pub(super) fn open(
    resolver: &FsResolver,
    scope: &FsScopePath,
    mode: OpenMode,
) -> Result<Box<dyn AsyncFsFile>, FsError> {
    let ctx = resolver.context(scope)?;
    let root_id = file_id(&ctx.root_stat);
    let allow_missing = !matches!(mode, OpenMode::Read);
    let (file, target_id) = match resolver.resolve(&ctx, scope.relative(), true, allow_missing)? {
        Resolved::Root => open_root_target(&ctx, mode)?,
        Resolved::Entry(entry) => open_entry_target(&entry, mode)?,
    };
    Ok(Box::new(TokioFsFile::new(
        file,
        resolver.clone(),
        scope.clone(),
        root_id,
        target_id,
        scope.entry_name().to_owned(),
    )))
}

fn open_flags(mode: OpenMode) -> (OFlags, Mode) {
    let create = Mode::RUSR | Mode::WUSR | Mode::RGRP | Mode::WGRP | Mode::ROTH | Mode::WOTH;
    match mode {
        OpenMode::Read => (OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty()),
        OpenMode::Write => (
            OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::NONBLOCK,
            create,
        ),
        OpenMode::ReadWrite => (OFlags::RDWR | OFlags::CREATE | OFlags::NONBLOCK, create),
    }
}

fn open_root_target(ctx: &CallContext, mode: OpenMode) -> Result<(std::fs::File, FileId), FsError> {
    if ctx.root_is_dir() {
        return Err(FsError::Io);
    }
    let (flags, create) = open_flags(mode);
    let fd = ctx.open_root(flags, create)?;
    let file = std::fs::File::from(fd);
    let stat = fstat(&file).map_err(map_errno)?;
    if is_dir(&stat) {
        return Err(FsError::Io);
    }
    if !is_file(&stat) {
        return Err(FsError::Denied);
    }
    let id = file_id(&stat);
    if id != file_id(&ctx.root_stat) {
        return Err(FsError::Denied);
    }
    Ok((file, id))
}

fn open_entry_target(
    entry: &ResolvedEntry,
    mode: OpenMode,
) -> Result<(std::fs::File, FileId), FsError> {
    if entry.exists {
        let stat = entry.stat.as_ref().ok_or(FsError::Io)?;
        if is_dir(stat) {
            return Err(FsError::Io);
        }
        if is_symlink(stat) || !is_file(stat) {
            return Err(FsError::Denied);
        }
    } else if matches!(mode, OpenMode::Read) {
        return Err(FsError::NotFound);
    }
    let (flags, create) = open_flags(mode);
    let fd = entry.open_fd(flags, create)?;
    let file = std::fs::File::from(fd);
    let stat = fstat(&file).map_err(map_errno)?;
    if is_dir(&stat) {
        return Err(FsError::Io);
    }
    if !is_file(&stat) {
        return Err(FsError::Denied);
    }
    Ok((file, file_id(&stat)))
}

pub(super) fn read_dir(resolver: &FsResolver, scope: &FsScopePath) -> Result<DirListing, FsError> {
    let ctx = resolver.context(scope)?;
    match resolver.resolve(&ctx, scope.relative(), true, false)? {
        Resolved::Root => {
            if !ctx.root_is_dir() {
                return Err(FsError::Io);
            }
            read_dir_entries(&ctx, &ctx.root_fd, &[])
        }
        Resolved::Entry(entry) => {
            let stat = entry.stat.as_ref().ok_or(FsError::NotFound)?;
            if !is_dir(stat) {
                return Err(FsError::Io);
            }
            let fd = entry.open_fd(OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
            read_dir_entries(&ctx, &fd, &entry.components)
        }
    }
}

fn read_dir_entries(
    ctx: &CallContext,
    dir_fd: &OwnedFd,
    base: &[String],
) -> Result<DirListing, FsError> {
    let dir = Dir::read_from(dir_fd).map_err(map_errno)?;
    let mut entries: BTreeMap<String, FsEntry> = BTreeMap::new();
    let mut truncated = false;
    for item in dir {
        let item = item.map_err(map_errno)?;
        let Ok(name) = item.file_name().to_str() else {
            continue;
        };
        let name = name.to_owned();
        if validate_entry_name(&name).is_err() {
            continue;
        }
        let mut candidate = base.to_vec();
        candidate.push(name.clone());
        if is_denied(&ctx.denied, &ctx.absolute(&candidate)) {
            continue;
        }
        let Ok(stat) = statat(dir_fd, &name, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        let Ok(fs_entry) = entry_from_stat(&name, &stat) else {
            continue;
        };
        entries.insert(name, fs_entry);
        if entries.len() > DIR_LISTING_MAX_ENTRIES {
            truncated = true;
            entries.pop_last();
        }
    }
    DirListing::try_new(entries.into_values().collect(), truncated).map_err(|_| FsError::Io)
}

pub(super) fn stat(resolver: &FsResolver, scope: &FsScopePath) -> Result<FsEntry, FsError> {
    let ctx = resolver.context(scope)?;
    let stat = match resolver.resolve(&ctx, scope.relative(), false, false)? {
        Resolved::Root => ctx.root_stat,
        Resolved::Entry(entry) => entry.stat.ok_or(FsError::NotFound)?,
    };
    entry_from_stat(scope.entry_name(), &stat)
}

pub(super) fn mkdir(
    resolver: &FsResolver,
    scope: &FsScopePath,
    parents: bool,
) -> Result<(), FsError> {
    let ctx = resolver.context(scope)?;
    if scope.relative().is_root() {
        return Err(FsError::Exists);
    }
    let components: Vec<String> = scope
        .relative()
        .as_str()
        .split('/')
        .map(str::to_owned)
        .collect();
    if parents {
        mkdir_parents(&ctx, &components)
    } else {
        mkdir_one(resolver, &ctx, &components)
    }
}

fn mkdir_one(
    resolver: &FsResolver,
    ctx: &CallContext,
    components: &[String],
) -> Result<(), FsError> {
    let (name, parent_components) = components.split_last().ok_or(FsError::Denied)?;
    let parent_rel = RelPath::try_new(parent_components.join("/")).map_err(|_| FsError::Denied)?;
    let parent = match resolver.resolve(ctx, &parent_rel, true, false)? {
        Resolved::Root => {
            if !ctx.root_is_dir() {
                return Err(FsError::Io);
            }
            (ctx.duplicate_root()?, Vec::new())
        }
        Resolved::Entry(entry) => {
            let stat = entry.stat.as_ref().ok_or(FsError::NotFound)?;
            if !is_dir(stat) {
                return Err(FsError::Io);
            }
            let fd = entry.open_fd(OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
            (fd, entry.components)
        }
    };
    let mut candidate = parent.1;
    candidate.push(name.clone());
    if is_denied(&ctx.denied, &ctx.absolute(&candidate)) {
        return Err(FsError::Denied);
    }
    match statat(&parent.0, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(_) => return Err(FsError::Exists),
        Err(Errno::NOENT) => {}
        Err(error) => return Err(map_errno(error)),
    }
    let mode = Mode::RWXU | Mode::RWXG | Mode::RWXO;
    mkdirat(&parent.0, name, mode).map_err(map_errno)
}

fn mkdir_parents(ctx: &CallContext, components: &[String]) -> Result<(), FsError> {
    if !ctx.root_is_dir() {
        return Err(FsError::NotFound);
    }
    let mut current = ctx.duplicate_root()?;
    let mut prefix: Vec<String> = Vec::new();
    for (index, name) in components.iter().enumerate() {
        let is_last = index + 1 == components.len();
        prefix.push(name.clone());
        if is_denied(&ctx.denied, &ctx.absolute(&prefix)) {
            return Err(FsError::Denied);
        }
        let Some(next) = mkdir_parent_step(&current, name, is_last)? else {
            return Ok(());
        };
        current = next;
    }
    Ok(())
}

fn mkdir_parent_step(
    parent: &OwnedFd,
    name: &str,
    is_last: bool,
) -> Result<Option<OwnedFd>, FsError> {
    match statat(parent, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) => {
            if is_last {
                return Err(FsError::Exists);
            }
            if is_symlink(&stat) {
                return Err(FsError::Denied);
            }
            if !is_dir(&stat) {
                return Err(FsError::Io);
            }
        }
        Err(Errno::NOENT) => {
            let mode = Mode::RWXU | Mode::RWXG | Mode::RWXO;
            mkdirat(parent, name, mode).map_err(map_errno)?;
            if is_last {
                return Ok(None);
            }
        }
        Err(error) => return Err(map_errno(error)),
    }
    openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map(Some)
    .map_err(map_errno)
}

/// Opens without device or FIFO side effects before reading usage (FS-71).
#[cfg(target_os = "linux")]
const USAGE_OPEN_FLAGS: OFlags = OFlags::PATH;
/// Platforms without `O_PATH` open read-only and never block.
#[cfg(not(target_os = "linux"))]
const USAGE_OPEN_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::NONBLOCK);

pub(super) fn statvfs(resolver: &FsResolver, scope: &FsScopePath) -> Result<FsUsage, FsError> {
    let ctx = resolver.context(scope)?;
    match resolver.resolve(&ctx, scope.relative(), true, false)? {
        Resolved::Root => usage_from_fd(&ctx.root_fd),
        Resolved::Entry(entry) => {
            if !entry.exists {
                return Err(FsError::NotFound);
            }
            let fd = entry.open_fd(USAGE_OPEN_FLAGS, Mode::empty())?;
            usage_from_fd(&fd)
        }
    }
}

fn usage_from_fd(fd: impl AsFd) -> Result<FsUsage, FsError> {
    let stat = fstatvfs(fd).map_err(map_errno)?;
    usage_from_counts(stat.f_blocks, stat.f_bfree, stat.f_frsize)
}

pub(super) fn read_text(resolver: &FsResolver, scope: &FsScopePath) -> Result<String, FsError> {
    let ctx = resolver.context(scope)?;
    match resolver.resolve(&ctx, scope.relative(), true, false)? {
        Resolved::Root => {
            require_regular_file(&ctx.root_stat)?;
            if size(&ctx.root_stat) > TEXT_READ_MAX_BYTES as u64 {
                return Err(FsError::TooLarge);
            }
            let mut file = std::fs::File::from(ctx.duplicate_root()?);
            read_text_file(&mut file)
        }
        Resolved::Entry(entry) => {
            let stat = entry.stat.as_ref().ok_or(FsError::NotFound)?;
            require_regular_file(stat)?;
            if size(stat) > TEXT_READ_MAX_BYTES as u64 {
                return Err(FsError::TooLarge);
            }
            let fd = entry.open_fd(OFlags::RDONLY | OFlags::NONBLOCK, Mode::empty())?;
            let mut file = std::fs::File::from(fd);
            let stat = fstat(&file).map_err(map_errno)?;
            require_regular_file(&stat)?;
            if size(&stat) > TEXT_READ_MAX_BYTES as u64 {
                return Err(FsError::TooLarge);
            }
            read_text_file(&mut file)
        }
    }
}

fn read_text_file(file: &mut std::fs::File) -> Result<String, FsError> {
    let limit = u64::try_from(TEXT_READ_MAX_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| super::resolve::map_io(&error))?;
    if bytes.len() > TEXT_READ_MAX_BYTES {
        return Err(FsError::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| FsError::Io)
}
