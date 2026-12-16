//! Confined path resolution for the asynchronous filesystem provider.

use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use lattice_wasm_engine::FsScopePath;
use lattice_wasm_runtime::{EntryKind, FsEntry, RelPath};

use lattice_wasm_runtime::FsError;

const MAX_SYMLINK_EXPANSIONS: usize = 40;

pub(super) struct CallContext {
    pub(super) root: PathBuf,
    pub(super) denied: Vec<PathBuf>,
}

pub(super) struct ResolvedPath {
    pub(super) path: PathBuf,
    pub(super) exists: bool,
    pub(super) metadata: Option<std::fs::Metadata>,
}

pub(super) struct FsResolver {
    denied: Vec<PathBuf>,
}

impl FsResolver {
    pub(super) fn new(denied: Vec<PathBuf>) -> Self {
        Self { denied }
    }

    async fn denied_now(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for path in &self.denied {
            push_unique(&mut out, path.clone());
            if let Ok(canonical) = tokio::fs::canonicalize(path).await {
                push_unique(&mut out, canonical);
            }
        }
        out
    }

    pub(super) async fn context(&self, scope: &FsScopePath) -> Result<CallContext, FsError> {
        let root = scope.root().to_path_buf();
        if !root.is_absolute() {
            return Err(FsError::Denied);
        }
        let denied = self.denied_now().await;
        let meta = tokio::fs::symlink_metadata(&root)
            .await
            .map_err(|error| map_io(&error))?;
        if !meta.is_dir() || meta.file_type().is_symlink() || is_denied(&denied, &root) {
            return Err(FsError::Denied);
        }
        let canonical = tokio::fs::canonicalize(&root)
            .await
            .map_err(|_| FsError::Denied)?;
        if canonical != root {
            return Err(FsError::Denied);
        }
        Ok(CallContext { root, denied })
    }

    pub(super) async fn resolve(
        &self,
        ctx: &CallContext,
        relative: &RelPath,
        follow_final: bool,
        allow_missing_final: bool,
    ) -> Result<ResolvedPath, FsError> {
        let mut components = path_components(relative);
        let mut expansions = 0_usize;
        loop {
            if components.is_empty() {
                return root_entry(ctx).await;
            }
            match walk_components(ctx, &components, follow_final, allow_missing_final).await? {
                Walk::Resolved(resolved) => return Ok(resolved),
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
}

enum Walk {
    Resolved(ResolvedPath),
    Follow(Vec<String>),
}

async fn root_entry(ctx: &CallContext) -> Result<ResolvedPath, FsError> {
    let meta = tokio::fs::symlink_metadata(&ctx.root)
        .await
        .map_err(|error| map_io(&error))?;
    if is_denied(&ctx.denied, &ctx.root) {
        return Err(FsError::Denied);
    }
    Ok(ResolvedPath {
        path: ctx.root.clone(),
        exists: true,
        metadata: Some(meta),
    })
}

async fn walk_components(
    ctx: &CallContext,
    components: &[String],
    follow_final: bool,
    allow_missing_final: bool,
) -> Result<Walk, FsError> {
    let mut prefix: Vec<String> = Vec::new();
    for (index, component) in components.iter().enumerate() {
        prefix.push(component.clone());
        let rel_text = prefix.join("/");
        let candidate = ctx.root.join(&rel_text);
        if is_denied(&ctx.denied, &candidate) {
            return Err(FsError::Denied);
        }
        let is_last = index + 1 == components.len();
        let meta = match tokio::fs::symlink_metadata(&candidate).await {
            Ok(meta) => meta,
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && is_last
                    && allow_missing_final =>
            {
                return Ok(Walk::Resolved(ResolvedPath {
                    path: candidate,
                    exists: false,
                    metadata: None,
                }));
            }
            Err(error) => return Err(map_io(&error)),
        };
        if meta.file_type().is_symlink() {
            if is_last && !follow_final {
                return Ok(Walk::Resolved(ResolvedPath {
                    path: candidate,
                    exists: true,
                    metadata: Some(meta),
                }));
            }
            let next = follow_symlink(ctx, &prefix, &components[index + 1..]).await?;
            return Ok(Walk::Follow(next));
        }
        if is_last {
            return Ok(Walk::Resolved(ResolvedPath {
                path: candidate,
                exists: true,
                metadata: Some(meta),
            }));
        }
    }
    Err(FsError::Io)
}

async fn follow_symlink(
    ctx: &CallContext,
    prefix: &[String],
    remaining: &[String],
) -> Result<Vec<String>, FsError> {
    let candidate = ctx.root.join(prefix.join("/"));
    let link = tokio::fs::read_link(&candidate)
        .await
        .map_err(|error| map_io(&error))?;
    let base = &prefix[..prefix.len() - 1];
    let target = normalize_link_target(&ctx.root, base, &link)?;
    let target_rel = RelPath::try_new(target.join("/")).map_err(|_| FsError::Denied)?;
    if target_rel.as_str().is_empty() && !remaining.is_empty() {
        return Err(FsError::Denied);
    }
    if is_denied(&ctx.denied, &ctx.root.join(target_rel.as_str())) {
        return Err(FsError::Denied);
    }
    let mut next = target;
    next.extend_from_slice(remaining);
    Ok(next)
}

fn path_components(relative: &RelPath) -> Vec<String> {
    if relative.is_root() {
        Vec::new()
    } else {
        relative.as_str().split('/').map(str::to_owned).collect()
    }
}

fn normalize_link_target(
    root: &Path,
    base: &[String],
    target: &Path,
) -> Result<Vec<String>, FsError> {
    if target.is_relative() {
        let mut position = base.to_vec();
        apply_components(&mut position, target)?;
        Ok(position)
    } else {
        let root_parts = root_components(root)?;
        let mut absolute = Vec::new();
        apply_components(&mut absolute, target)?;
        if absolute.len() < root_parts.len()
            || !absolute
                .iter()
                .zip(&root_parts)
                .all(|(left, right)| left == right)
        {
            return Err(FsError::Denied);
        }
        Ok(absolute[root_parts.len()..].to_vec())
    }
}

fn apply_components(position: &mut Vec<String>, target: &Path) -> Result<(), FsError> {
    for component in target.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Prefix(_) => return Err(FsError::Denied),
            Component::ParentDir => {
                if position.pop().is_none() {
                    return Err(FsError::Denied);
                }
            }
            Component::Normal(name) => {
                position.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
        }
    }
    Ok(())
}

fn root_components(root: &Path) -> Result<Vec<String>, FsError> {
    let mut parts = Vec::new();
    for component in root.components() {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::ParentDir | Component::Prefix(_) => return Err(FsError::Denied),
            Component::Normal(name) => {
                parts.push(name.to_str().ok_or(FsError::Denied)?.to_owned());
            }
        }
    }
    Ok(parts)
}

fn push_unique(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.contains(&path) {
        paths.push(path);
    }
}

pub(super) fn is_denied(denied: &[PathBuf], path: &Path) -> bool {
    denied.iter().any(|denied| path.starts_with(denied))
}

pub(super) fn map_io(error: &std::io::Error) -> FsError {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::NotFound => FsError::NotFound,
        ErrorKind::AlreadyExists => FsError::Exists,
        ErrorKind::DirectoryNotEmpty => FsError::NotEmpty,
        ErrorKind::PermissionDenied => FsError::Denied,
        _ => FsError::Io,
    }
}

pub(super) fn entry_from_metadata(
    name: &str,
    metadata: &std::fs::Metadata,
) -> Result<FsEntry, FsError> {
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

pub(super) fn mtime_millis(metadata: &std::fs::Metadata) -> i64 {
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
pub(super) fn etag(metadata: &std::fs::Metadata) -> String {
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
pub(super) fn etag(metadata: &std::fs::Metadata) -> String {
    let mtime = mtime_millis(metadata);
    format!("0:0:{}:{mtime}:0:{mtime}:0", metadata.len())
}
