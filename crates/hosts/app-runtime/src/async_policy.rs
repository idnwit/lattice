//! Permission-wrapper layer over raw async filesystem and network providers
//! (`docs/specs/app_sdk/15-wasm-runtime-capabilities.md`).

use std::path::PathBuf;

use lattice_wasm_engine::{
    AsyncFsFile, AsyncFsHost, AsyncNetHost, AsyncTcpStream, BoxFuture, FsScopePath, RawFsProvider,
    RawNetProvider,
};
use lattice_wasm_runtime::{
    AccessMode, CapabilityResource, DirListing, FsEntry, FsError, FsUsage, NetError, NetRequired,
    NetTarget, OpenMode, RemoveMode, SeekWhence, authorize_fs, authorize_net,
};

/// Permission-checking filesystem host wrapping a raw confined provider.
///
/// Every operation re-evaluates the declared `fs` resources, fail-closed.
pub struct PolicyFsHost<P> {
    inner: P,
    resources: Vec<CapabilityResource>,
    project_root: Option<PathBuf>,
}

impl<P: RawFsProvider> PolicyFsHost<P> {
    /// Builds one wrapper over `inner` with the declared `fs` resources and
    /// the bound canonical project root, if any.
    pub fn new(
        inner: P,
        resources: Vec<CapabilityResource>,
        project_root: Option<PathBuf>,
    ) -> Self {
        Self {
            inner,
            resources,
            project_root,
        }
    }

    fn scope(&self, path: &str, required: AccessMode) -> Result<FsScopePath, FsError> {
        let auth = authorize_fs(&self.resources, self.project_root.is_some(), path, required)
            .map_err(|_| FsError::Denied)?;
        let root = match auth.level() {
            lattice_wasm_runtime::ResourceLevel::Project => {
                let base = self.project_root.as_ref().ok_or(FsError::Denied)?;
                if auth.target().is_empty() {
                    base.clone()
                } else {
                    base.join(auth.target())
                }
            }
            lattice_wasm_runtime::ResourceLevel::Global => PathBuf::from(auth.target()),
        };
        let entry_name = path.rsplit('/').next().unwrap_or_default().to_owned();
        FsScopePath::try_new_named(root, auth.relative().clone(), entry_name)
    }

    fn project_bound(&self) -> bool {
        self.project_root.is_some()
    }
}

impl<P: RawFsProvider> AsyncFsHost for PolicyFsHost<P> {
    fn open(
        &self,
        path: String,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        let required = match mode {
            OpenMode::Read => AccessMode::Read,
            OpenMode::Write => AccessMode::Write,
            OpenMode::ReadWrite => AccessMode::ReadWrite,
        };
        let scope = self.scope(&path, required);
        Box::pin(async move {
            let scope = scope?;
            let file = self.inner.open(scope, mode).await?;
            Ok(Box::new(PolicyFsFile {
                inner: file,
                resources: self.resources.clone(),
                project_bound: self.project_bound(),
                path,
                mode,
            }) as Box<dyn AsyncFsFile>)
        })
    }

    fn read_dir(&self, path: String) -> BoxFuture<'_, Result<DirListing, FsError>> {
        let scope = self.scope(&path, AccessMode::Read);
        Box::pin(async move {
            let scope = scope?;
            self.inner.read_dir(scope).await
        })
    }

    fn stat(&self, path: String) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        let scope = self.scope(&path, AccessMode::Read);
        Box::pin(async move {
            let scope = scope?;
            self.inner.stat(scope).await
        })
    }

    fn mkdir(&self, path: String, parents: bool) -> BoxFuture<'_, Result<(), FsError>> {
        let scope = self.scope(&path, AccessMode::Write);
        Box::pin(async move {
            let scope = scope?;
            self.inner.mkdir(scope, parents).await
        })
    }

    fn rename(
        &self,
        from: String,
        to: String,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        let from_scope = self.scope(&from, AccessMode::Write);
        let to_scope = self.scope(&to, AccessMode::Write);
        Box::pin(async move {
            let from_scope = from_scope?;
            let to_scope = to_scope?;
            self.inner.rename(from_scope, to_scope, overwrite).await
        })
    }

    fn remove(
        &self,
        path: String,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        let scope = self.scope(&path, AccessMode::Write);
        Box::pin(async move {
            let scope = scope?;
            self.inner.remove(scope, mode, if_match).await
        })
    }

    fn write_file(
        &self,
        path: String,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        let scope = self.scope(&path, AccessMode::Write);
        Box::pin(async move {
            let scope = scope?;
            self.inner.write_file(scope, bytes, if_match).await
        })
    }

    fn read_text(&self, path: String) -> BoxFuture<'_, Result<String, FsError>> {
        let scope = self.scope(&path, AccessMode::Read);
        Box::pin(async move {
            let scope = scope?;
            self.inner.read_text(scope).await
        })
    }

    fn statvfs(&self, path: String) -> BoxFuture<'_, Result<FsUsage, FsError>> {
        let scope = self.scope(&path, AccessMode::Statvfs);
        Box::pin(async move {
            let scope = scope?;
            self.inner.statvfs(scope).await
        })
    }
}

struct PolicyFsFile {
    inner: Box<dyn AsyncFsFile>,
    resources: Vec<CapabilityResource>,
    project_bound: bool,
    path: String,
    mode: OpenMode,
}

impl PolicyFsFile {
    fn check(&self, required: AccessMode) -> Result<(), FsError> {
        authorize_fs(&self.resources, self.project_bound, &self.path, required)
            .map(|_| ())
            .map_err(|_| FsError::Denied)
    }
}

impl AsyncFsFile for PolicyFsFile {
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>> {
        let check = if self.mode.needs_read() {
            self.check(AccessMode::Read)
        } else {
            Err(FsError::Denied)
        };
        Box::pin(async move {
            check?;
            self.inner.read(max_bytes).await
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>> {
        let check = if self.mode.needs_write() {
            self.check(AccessMode::Write)
        } else {
            Err(FsError::Denied)
        };
        Box::pin(async move {
            check?;
            self.inner.write(bytes).await
        })
    }

    fn seek(&mut self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>> {
        let required = match self.mode {
            OpenMode::Read => AccessMode::Read,
            OpenMode::Write => AccessMode::Write,
            OpenMode::ReadWrite => AccessMode::ReadWrite,
        };
        let check = self.check(required);
        Box::pin(async move {
            check?;
            self.inner.seek(offset, whence).await
        })
    }

    fn stat(&mut self) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        let check = if self.mode.needs_read() {
            self.check(AccessMode::Read)
        } else {
            Err(FsError::Denied)
        };
        Box::pin(async move {
            check?;
            self.inner.stat().await
        })
    }
}

/// Permission-checking outbound network host wrapping a raw provider.
pub struct PolicyNetHost<P> {
    inner: P,
    resources: Vec<CapabilityResource>,
    project_bound: bool,
}

impl<P: RawNetProvider> PolicyNetHost<P> {
    /// Builds one wrapper over `inner` with the declared `net` resources.
    pub fn new(inner: P, resources: Vec<CapabilityResource>, project_bound: bool) -> Self {
        Self {
            inner,
            resources,
            project_bound,
        }
    }
}

fn map_net_auth(error: lattice_wasm_runtime::NetAuthError) -> NetError {
    match error {
        lattice_wasm_runtime::NetAuthError::InvalidTarget => NetError::InvalidTarget,
        lattice_wasm_runtime::NetAuthError::NoProject
        | lattice_wasm_runtime::NetAuthError::Denied => NetError::Denied,
    }
}

impl<P: RawNetProvider> AsyncNetHost for PolicyNetHost<P> {
    fn connect(
        &self,
        host: String,
        port: u16,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncTcpStream>, NetError>> {
        let auth = authorize_net(
            &self.resources,
            self.project_bound,
            &host,
            port,
            NetRequired::Connect,
        )
        .map_err(map_net_auth);
        let target = NetTarget::try_new(&host, port).map_err(|_| NetError::InvalidTarget);
        Box::pin(async move {
            auth?;
            let target = target?;
            let stream = self.inner.connect(target.clone()).await?;
            Ok(Box::new(PolicyNetStream {
                inner: stream,
                resources: self.resources.clone(),
                project_bound: self.project_bound,
                host: target.host().to_owned(),
                port: target.port(),
            }) as Box<dyn AsyncTcpStream>)
        })
    }
}

struct PolicyNetStream {
    inner: Box<dyn AsyncTcpStream>,
    resources: Vec<CapabilityResource>,
    project_bound: bool,
    host: String,
    port: u16,
}

impl PolicyNetStream {
    fn check(&self, required: NetRequired) -> Result<(), NetError> {
        authorize_net(
            &self.resources,
            self.project_bound,
            &self.host,
            self.port,
            required,
        )
        .map(|_| ())
        .map_err(map_net_auth)
    }
}

impl AsyncTcpStream for PolicyNetStream {
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>> {
        let check = self.check(NetRequired::Read);
        Box::pin(async move {
            check?;
            self.inner.read(max_bytes).await
        })
    }

    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>> {
        let check = self.check(NetRequired::Write);
        Box::pin(async move {
            check?;
            self.inner.write(bytes).await
        })
    }

    fn shutdown(&mut self) -> BoxFuture<'_, Result<(), NetError>> {
        let check = self.check(NetRequired::Write);
        Box::pin(async move {
            check?;
            self.inner.shutdown().await
        })
    }
}
