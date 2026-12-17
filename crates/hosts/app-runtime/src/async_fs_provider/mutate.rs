//! Mutating operations of the anchored async filesystem provider.

use std::io::Write;
use std::time::UNIX_EPOCH;

use lattice_wasm_engine::FsScopePath;
use lattice_wasm_runtime::{FsError, RemoveMode, WRITE_MAX_BYTES};
use rustix::fd::OwnedFd;
use rustix::fs::{AtFlags, Dir, Mode, OFlags, Stat, openat, renameat, statat, unlinkat};
use rustix::io::Errno;

use super::meta::{etag, is_dir, is_file, is_symlink};
use super::resolve::{CallContext, FsResolver, Resolved, map_errno, map_io};

pub(super) fn rename(
    resolver: &FsResolver,
    from: &FsScopePath,
    to: &FsScopePath,
    overwrite: bool,
) -> Result<(), FsError> {
    if from.relative().is_root() || to.relative().is_root() {
        return Err(FsError::Denied);
    }
    let from_ctx = resolver.context(from)?;
    let to_ctx = resolver.context(to)?;
    let source = mutation_target(resolver, &from_ctx, from, false)?;
    let destination = mutation_target(resolver, &to_ctx, to, true)?;
    if destination.exists {
        if destination.stat.as_ref().is_some_and(is_symlink) {
            return Err(FsError::Denied);
        }
        if !overwrite {
            return Err(FsError::Exists);
        }
    }
    renameat(
        &source.parent_fd,
        &source.name,
        &destination.parent_fd,
        &destination.name,
    )
    .map_err(map_errno)
}

struct MutationTarget {
    parent_fd: OwnedFd,
    name: String,
    exists: bool,
    stat: Option<Stat>,
}

fn mutation_target(
    resolver: &FsResolver,
    ctx: &CallContext,
    scope: &FsScopePath,
    allow_missing: bool,
) -> Result<MutationTarget, FsError> {
    match resolver.resolve(ctx, scope.relative(), false, allow_missing)? {
        Resolved::Root => {
            let (parent_fd, name) = ctx.root_parent()?;
            Ok(MutationTarget {
                parent_fd,
                name,
                exists: true,
                stat: Some(ctx.root_stat),
            })
        }
        Resolved::Entry(entry) => {
            if !entry.exists && !allow_missing {
                return Err(FsError::NotFound);
            }
            Ok(MutationTarget {
                parent_fd: entry.parent_fd,
                name: entry.name,
                exists: entry.exists,
                stat: entry.stat,
            })
        }
    }
}

pub(super) fn remove(
    resolver: &FsResolver,
    scope: &FsScopePath,
    mode: RemoveMode,
    if_match: Option<String>,
) -> Result<(), FsError> {
    if mode == RemoveMode::Trash {
        return Err(FsError::Io);
    }
    if scope.relative().is_root() {
        return Err(FsError::Denied);
    }
    let ctx = resolver.context(scope)?;
    let Resolved::Entry(entry) = resolver.resolve(&ctx, scope.relative(), false, false)? else {
        return Err(FsError::Denied);
    };
    let stat = entry.stat.as_ref().ok_or(FsError::NotFound)?;
    if let Some(expected) = if_match.as_deref() {
        if !is_file(stat) {
            return Err(FsError::Changed);
        }
        if etag(stat) != expected {
            return Err(FsError::Changed);
        }
    }
    if is_dir(stat) {
        let fd = entry.open_fd(OFlags::RDONLY | OFlags::DIRECTORY, Mode::empty())?;
        if dir_has_entries(&fd)? {
            return Err(FsError::NotEmpty);
        }
        unlinkat(&entry.parent_fd, &entry.name, AtFlags::REMOVEDIR).map_err(map_errno)
    } else if is_file(stat) || is_symlink(stat) {
        unlinkat(&entry.parent_fd, &entry.name, AtFlags::empty()).map_err(map_errno)
    } else {
        Err(FsError::Io)
    }
}

fn dir_has_entries(fd: &OwnedFd) -> Result<bool, FsError> {
    let dir = Dir::read_from(fd).map_err(map_errno)?;
    for item in dir {
        let item = item.map_err(map_errno)?;
        let name = item.file_name().to_bytes();
        if name != b"." && name != b".." {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn write_file(
    resolver: &FsResolver,
    scope: &FsScopePath,
    bytes: &[u8],
    if_match: Option<String>,
) -> Result<String, FsError> {
    if bytes.len() > WRITE_MAX_BYTES {
        return Err(FsError::TooLarge);
    }
    let ctx = resolver.context(scope)?;
    match resolver.resolve(&ctx, scope.relative(), false, true)? {
        Resolved::Root => write_file_root(&ctx, bytes, if_match.as_deref()),
        Resolved::Entry(entry) => write_file_entry(&entry, bytes, if_match.as_deref()),
    }
}

fn check_if_match(
    stat: Option<&Stat>,
    exists: bool,
    if_match: Option<&str>,
) -> Result<(), FsError> {
    match (stat, if_match) {
        (Some(stat), Some(expected)) => {
            if !is_file(stat) {
                return Err(FsError::Io);
            }
            if etag(stat) != expected {
                return Err(FsError::Changed);
            }
            Ok(())
        }
        (None, Some(_)) if exists => Err(FsError::Changed),
        (None, Some(_)) => Err(FsError::Changed),
        _ => Ok(()),
    }
}

fn write_file_root(
    ctx: &CallContext,
    bytes: &[u8],
    if_match: Option<&str>,
) -> Result<String, FsError> {
    if ctx.root_is_dir() {
        return Err(FsError::Io);
    }
    if !is_file(&ctx.root_stat) {
        return Err(FsError::Io);
    }
    if let Some(expected) = if_match
        && etag(&ctx.root_stat) != expected
    {
        return Err(FsError::Changed);
    }
    let (parent_fd, name) = ctx.root_parent()?;
    atomic_write(&parent_fd, &name, bytes)?;
    let stat = statat(&parent_fd, &name, AtFlags::SYMLINK_NOFOLLOW).map_err(map_errno)?;
    if !is_file(&stat) {
        return Err(FsError::Io);
    }
    Ok(etag(&stat))
}

fn write_file_entry(
    entry: &super::resolve::ResolvedEntry,
    bytes: &[u8],
    if_match: Option<&str>,
) -> Result<String, FsError> {
    if entry.exists {
        let stat = entry.stat.as_ref().ok_or(FsError::Io)?;
        if is_symlink(stat) {
            return Err(FsError::Denied);
        }
        if !is_file(stat) {
            return Err(FsError::Io);
        }
        check_if_match(Some(stat), true, if_match)?;
    } else {
        check_if_match(None, false, if_match)?;
    }
    atomic_write(&entry.parent_fd, &entry.name, bytes)?;
    let stat =
        statat(&entry.parent_fd, &entry.name, AtFlags::SYMLINK_NOFOLLOW).map_err(map_errno)?;
    if !is_file(&stat) {
        return Err(FsError::Io);
    }
    Ok(etag(&stat))
}

fn atomic_write(parent_fd: &OwnedFd, name: &str, bytes: &[u8]) -> Result<(), FsError> {
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let pid = std::process::id();
    let mut temporary: Option<(String, std::fs::File)> = None;
    for attempt in 0..8_u32 {
        let candidate = format!(".{name}.tmp.{pid}.{nanos}.{attempt}");
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mode = Mode::RUSR | Mode::WUSR | Mode::RGRP | Mode::WGRP | Mode::ROTH | Mode::WOTH;
        match openat(parent_fd, &candidate, flags, mode) {
            Ok(fd) => {
                temporary = Some((candidate, std::fs::File::from(fd)));
                break;
            }
            Err(Errno::EXIST) => {}
            Err(error) => return Err(map_errno(error)),
        }
    }
    let Some((candidate, mut file)) = temporary else {
        return Err(FsError::Io);
    };
    let write_result = (|| -> Result<(), FsError> {
        file.write_all(bytes).map_err(|error| map_io(&error))?;
        file.flush().map_err(|error| map_io(&error))?;
        Ok(())
    })();
    drop(file);
    if let Err(error) = write_result {
        if unlinkat(parent_fd, &candidate, AtFlags::empty()).is_err() {
            // The original write error is returned; cleanup is best effort.
        }
        return Err(error);
    }
    if let Err(error) = renameat(parent_fd, &candidate, parent_fd, name) {
        if unlinkat(parent_fd, &candidate, AtFlags::empty()).is_err() {
            // The rename error is returned; cleanup is best effort.
        }
        return Err(map_errno(error));
    }
    Ok(())
}
