//! Anchored, blocking-pool filesystem provider for the 1.3.0 `fs` capability.

use std::path::PathBuf;

use lattice_wasm_engine::{AsyncFsFile, BoxFuture, FsScopePath, RawFsProvider};
use lattice_wasm_runtime::{DirListing, FsEntry, FsError, FsUsage, OpenMode, RemoveMode};

mod handle;
mod meta;
mod mutate;
mod ops;
mod resolve;
mod resolve_paths;

use resolve::FsResolver;

#[cfg(test)]
#[path = "async_fs_provider_tests.rs"]
mod tests;

/// Raw asynchronous filesystem provider confined to each authorized scope.
///
/// Every operation anchors on directory file descriptors opened from `/` with
/// no-follow traversal. Open handles recheck root identity, resolved path
/// identity, symlink confinement, and denied objects before every operation.
pub struct TokioFsProvider {
    resolver: FsResolver,
}

impl TokioFsProvider {
    /// Builds one provider denied from every configured object path
    /// (FS-28, FS-29).
    pub fn new(denied: Vec<PathBuf>) -> Self {
        Self {
            resolver: FsResolver::new(denied),
        }
    }

    async fn run<T, F>(&self, op: F) -> Result<T, FsError>
    where
        T: Send + 'static,
        F: FnOnce(&FsResolver) -> Result<T, FsError> + Send + 'static,
    {
        let resolver = self.resolver.clone();
        match tokio::task::spawn_blocking(move || op(&resolver)).await {
            Ok(result) => result,
            Err(_) => Err(FsError::Io),
        }
    }
}

impl RawFsProvider for TokioFsProvider {
    fn open(
        &self,
        scope: FsScopePath,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        Box::pin(self.run(move |resolver| ops::open(resolver, &scope, mode)))
    }

    fn read_dir(&self, scope: FsScopePath) -> BoxFuture<'_, Result<DirListing, FsError>> {
        Box::pin(self.run(move |resolver| ops::read_dir(resolver, &scope)))
    }

    fn stat(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        Box::pin(self.run(move |resolver| ops::stat(resolver, &scope)))
    }

    fn mkdir(&self, scope: FsScopePath, parents: bool) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.run(move |resolver| ops::mkdir(resolver, &scope, parents)))
    }

    fn rename(
        &self,
        from: FsScopePath,
        to: FsScopePath,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.run(move |resolver| mutate::rename(resolver, &from, &to, overwrite)))
    }

    fn remove(
        &self,
        scope: FsScopePath,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(self.run(move |resolver| mutate::remove(resolver, &scope, mode, if_match)))
    }

    fn write_file(
        &self,
        scope: FsScopePath,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(self.run(move |resolver| mutate::write_file(resolver, &scope, &bytes, if_match)))
    }

    fn read_text(&self, scope: FsScopePath) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(self.run(move |resolver| ops::read_text(resolver, &scope)))
    }

    fn statvfs(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsUsage, FsError>> {
        Box::pin(self.run(move |resolver| ops::statvfs(resolver, &scope)))
    }
}
