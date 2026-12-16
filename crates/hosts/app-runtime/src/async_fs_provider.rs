//! Tokio-backed raw filesystem provider for the 1.3.0 `fs` capability.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lattice_wasm_engine::{AsyncFsFile, BoxFuture, FsScopePath, RawFsProvider};
use lattice_wasm_runtime::{
    DIR_LISTING_MAX_ENTRIES, DirListing, FsEntry, FsError, OpenMode, RelPath, RemoveMode,
    TEXT_READ_MAX_BYTES, WRITE_MAX_BYTES, validate_entry_name,
};
use tokio::io::AsyncWriteExt;

mod handle;
mod resolve;

use handle::TokioFsFile;
use resolve::{CallContext, FsResolver, entry_from_metadata, etag, is_denied, map_io};

/// Raw asynchronous filesystem provider confined to each authorized scope.
pub struct TokioFsProvider {
    resolver: FsResolver,
}

impl TokioFsProvider {
    /// Builds one provider denied from every configured object path
    /// (FS-28, Fs-29).
    pub fn new(denied: Vec<PathBuf>) -> Self {
        Self {
            resolver: FsResolver::new(denied),
        }
    }

    async fn open_impl(
        &self,
        scope: FsScopePath,
        mode: OpenMode,
    ) -> Result<Box<dyn AsyncFsFile>, FsError> {
        let ctx = self.resolver.context(&scope).await?;
        let allow_missing = !matches!(mode, OpenMode::Read);
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), true, allow_missing)
            .await?;
        if resolved.exists {
            let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
            if meta.is_dir() {
                return Err(FsError::Io);
            }
            if meta.file_type().is_symlink() {
                return Err(FsError::Denied);
            }
        }
        let mut options = tokio::fs::OpenOptions::new();
        match mode {
            OpenMode::Read => {
                options.read(true);
            }
            OpenMode::Write => {
                options.write(true).create(true).truncate(true);
            }
            OpenMode::ReadWrite => {
                options.read(true).write(true).create(true);
            }
        }
        let file = options
            .open(&resolved.path)
            .await
            .map_err(|error| map_io(&error))?;
        let name = scope
            .relative()
            .as_str()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        Ok(Box::new(TokioFsFile::new(file, name)))
    }

    async fn read_dir_impl(&self, scope: FsScopePath) -> Result<DirListing, FsError> {
        let ctx = self.resolver.context(&scope).await?;
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), true, false)
            .await?;
        let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
        if !meta.is_dir() {
            return Err(FsError::Io);
        }
        let mut read = tokio::fs::read_dir(&resolved.path)
            .await
            .map_err(|error| map_io(&error))?;
        let mut entries: BTreeMap<String, FsEntry> = BTreeMap::new();
        let mut truncated = false;
        while let Some(entry) = read.next_entry().await.map_err(|error| map_io(&error))? {
            let name = match entry.file_name().to_str() {
                Some(name) => name.to_owned(),
                None => continue,
            };
            if validate_entry_name(&name).is_err() {
                continue;
            }
            let child = resolved.path.join(&name);
            if is_denied(&ctx.denied, &child) {
                continue;
            }
            let Ok(metadata) = tokio::fs::symlink_metadata(&child).await else {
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

    async fn stat_impl(&self, scope: FsScopePath) -> Result<FsEntry, FsError> {
        let ctx = self.resolver.context(&scope).await?;
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), false, false)
            .await?;
        let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
        let name = if scope.relative().is_root() {
            ""
        } else {
            scope
                .relative()
                .as_str()
                .rsplit('/')
                .next()
                .unwrap_or_default()
        };
        entry_from_metadata(name, meta)
    }

    async fn mkdir_impl(&self, scope: FsScopePath, parents: bool) -> Result<(), FsError> {
        let ctx = self.resolver.context(&scope).await?;
        let components: Vec<String> = if scope.relative().is_root() {
            return Err(FsError::Exists);
        } else {
            scope
                .relative()
                .as_str()
                .split('/')
                .map(str::to_owned)
                .collect()
        };
        if parents {
            self.mkdir_parents(&ctx, &components).await
        } else {
            self.mkdir_one(&ctx, &components).await
        }
    }

    async fn mkdir_one(&self, ctx: &CallContext, components: &[String]) -> Result<(), FsError> {
        let parent_rel = RelPath::try_new(components[..components.len() - 1].join("/"))
            .map_err(|_| FsError::Denied)?;
        let parent = self.resolver.resolve(ctx, &parent_rel, true, false).await?;
        let parent_meta = parent.metadata.as_ref().ok_or(FsError::Io)?;
        if !parent_meta.is_dir() {
            return Err(FsError::Io);
        }
        let target = parent.path.join(&components[components.len() - 1]);
        if is_denied(&ctx.denied, &target) {
            return Err(FsError::Denied);
        }
        match tokio::fs::symlink_metadata(&target).await {
            Ok(_) => return Err(FsError::Exists),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(map_io(&error)),
        }
        tokio::fs::create_dir(&target)
            .await
            .map_err(|error| map_io(&error))
    }

    async fn mkdir_parents(&self, ctx: &CallContext, components: &[String]) -> Result<(), FsError> {
        let mut prefix: Vec<String> = Vec::new();
        for (index, component) in components.iter().enumerate() {
            prefix.push(component.clone());
            let rel = RelPath::try_new(prefix.join("/")).map_err(|_| FsError::Denied)?;
            let candidate = ctx.root.join(rel.as_str());
            if is_denied(&ctx.denied, &candidate) {
                return Err(FsError::Denied);
            }
            let is_last = index + 1 == components.len();
            match tokio::fs::symlink_metadata(&candidate).await {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(FsError::Denied);
                    }
                    if is_last {
                        return Err(FsError::Exists);
                    }
                    if !meta.is_dir() {
                        return Err(FsError::Io);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    tokio::fs::create_dir(&candidate)
                        .await
                        .map_err(|error| map_io(&error))?;
                }
                Err(error) => return Err(map_io(&error)),
            }
        }
        Ok(())
    }

    async fn rename_impl(
        &self,
        from: FsScopePath,
        to: FsScopePath,
        overwrite: bool,
    ) -> Result<(), FsError> {
        let from_ctx = self.resolver.context(&from).await?;
        let to_ctx = self.resolver.context(&to).await?;
        let source = self
            .resolver
            .resolve(&from_ctx, from.relative(), false, false)
            .await?;
        let destination = self
            .resolver
            .resolve(&to_ctx, to.relative(), false, true)
            .await?;
        if destination.exists {
            let meta = destination.metadata.as_ref().ok_or(FsError::Io)?;
            if meta.file_type().is_symlink() {
                return Err(FsError::Denied);
            }
            if !overwrite {
                return Err(FsError::Exists);
            }
        }
        tokio::fs::rename(&source.path, &destination.path)
            .await
            .map_err(|error| map_io(&error))
    }

    async fn remove_impl(
        &self,
        scope: FsScopePath,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> Result<(), FsError> {
        if mode == RemoveMode::Trash {
            return Err(FsError::Io);
        }
        let ctx = self.resolver.context(&scope).await?;
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), false, false)
            .await?;
        let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
        if let Some(expected) = if_match.as_deref() {
            if !meta.is_file() {
                return Err(FsError::Changed);
            }
            if etag(meta) != expected {
                return Err(FsError::Changed);
            }
        }
        if meta.is_dir() {
            let mut read = tokio::fs::read_dir(&resolved.path)
                .await
                .map_err(|error| map_io(&error))?;
            if read
                .next_entry()
                .await
                .map_err(|error| map_io(&error))?
                .is_some()
            {
                return Err(FsError::NotEmpty);
            }
            tokio::fs::remove_dir(&resolved.path)
                .await
                .map_err(|error| map_io(&error))
        } else if meta.is_file() || meta.file_type().is_symlink() {
            tokio::fs::remove_file(&resolved.path)
                .await
                .map_err(|error| map_io(&error))
        } else {
            Err(FsError::Io)
        }
    }

    async fn write_file_impl(
        &self,
        scope: FsScopePath,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> Result<String, FsError> {
        if bytes.len() > WRITE_MAX_BYTES {
            return Err(FsError::TooLarge);
        }
        let ctx = self.resolver.context(&scope).await?;
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), false, true)
            .await?;
        if resolved.exists {
            let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
            if meta.file_type().is_symlink() {
                return Err(FsError::Denied);
            }
            if !meta.is_file() {
                return Err(FsError::Io);
            }
            if let Some(expected) = if_match.as_deref()
                && etag(meta) != expected
            {
                return Err(FsError::Changed);
            }
        } else if if_match.is_some() {
            return Err(FsError::Changed);
        }
        let parent = resolved.path.parent().ok_or(FsError::Denied)?;
        let name = resolved
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(FsError::Denied)?;
        atomic_write(parent, name, &bytes).await?;
        let meta = tokio::fs::metadata(&resolved.path)
            .await
            .map_err(|error| map_io(&error))?;
        Ok(etag(&meta))
    }

    async fn read_text_impl(&self, scope: FsScopePath) -> Result<String, FsError> {
        let ctx = self.resolver.context(&scope).await?;
        let resolved = self
            .resolver
            .resolve(&ctx, scope.relative(), true, false)
            .await?;
        let meta = resolved.metadata.as_ref().ok_or(FsError::Io)?;
        if !meta.is_file() {
            return Err(FsError::Io);
        }
        if meta.len() > TEXT_READ_MAX_BYTES as u64 {
            return Err(FsError::TooLarge);
        }
        let bytes = tokio::fs::read(&resolved.path)
            .await
            .map_err(|error| map_io(&error))?;
        if bytes.len() > TEXT_READ_MAX_BYTES {
            return Err(FsError::TooLarge);
        }
        String::from_utf8(bytes).map_err(|_| FsError::Io)
    }
}

impl RawFsProvider for TokioFsProvider {
    fn open(
        &self,
        scope: FsScopePath,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        Box::pin(self.open_impl(scope, mode))
    }

    fn read_dir(&self, scope: FsScopePath) -> BoxFuture<'_, Result<DirListing, FsError>> {
        Box::pin(self.read_dir_impl(scope))
    }

    fn stat(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        Box::pin(self.stat_impl(scope))
    }

    fn mkdir(&self, scope: FsScopePath, parents: bool) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.mkdir_impl(scope, parents))
    }

    fn rename(
        &self,
        from: FsScopePath,
        to: FsScopePath,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.rename_impl(from, to, overwrite))
    }

    fn remove(
        &self,
        scope: FsScopePath,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.remove_impl(scope, mode, if_match))
    }

    fn write_file(
        &self,
        scope: FsScopePath,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(self.write_file_impl(scope, bytes, if_match))
    }

    fn read_text(&self, scope: FsScopePath) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(self.read_text_impl(scope))
    }
}

async fn atomic_write(parent: &Path, name: &str, bytes: &[u8]) -> Result<(), FsError> {
    let nanos = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let pid = std::process::id();
    let mut temporary: Option<(PathBuf, tokio::fs::File)> = None;
    for attempt in 0..8_u32 {
        let candidate = parent.join(format!(".{name}.tmp.{pid}.{nanos}.{attempt}"));
        match tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
            .await
        {
            Ok(file) => {
                temporary = Some((candidate, file));
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(map_io(&error)),
        }
    }
    let Some((candidate, mut file)) = temporary else {
        return Err(FsError::Io);
    };
    let write_result = writer(&mut file, bytes).await;
    drop(file);
    if let Err(error) = write_result {
        // Best-effort cleanup of an incomplete temporary file.
        if tokio::fs::remove_file(&candidate).await.is_err() {
            // The original write error is returned; the temporary is unreachable.
        }
        return Err(error);
    }
    if let Err(error) = tokio::fs::rename(&candidate, parent.join(name)).await {
        // Best-effort cleanup of the temporary file on rename failure.
        if tokio::fs::remove_file(&candidate).await.is_err() {
            // The rename error is returned; cleanup failure is unreachable state.
        }
        return Err(map_io(&error));
    }
    Ok(())
}

async fn writer(file: &mut tokio::fs::File, bytes: &[u8]) -> Result<(), FsError> {
    file.write_all(bytes)
        .await
        .map_err(|error| map_io(&error))?;
    file.flush().await.map_err(|error| map_io(&error))
}
