//! Async capability ports for the 1.3.0 runner world: raw filesystem and
//! outbound TCP providers, their permission-wrapped host interfaces, and the
//! wasmtime resource table payloads.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use lattice_wasm_runtime::{
    DirListing, FsEntry, FsError, FsUsage, NetError, NetTarget, OpenMode, RelPath, RemoveMode,
    SeekWhence, TimerError, TimerGrant, TimerPort,
};

use crate::host::ProcessHost;

/// One boxed, `Send` host-provider future.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One authorization-confined filesystem path handed to a raw provider.
///
/// `root` is the canonical scope root: the project root joined with the
/// matched project target, or the matched global absolute target. `relative`
/// is the request path below that root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FsScopePath {
    root: PathBuf,
    relative: RelPath,
    entry_name: String,
}

impl FsScopePath {
    /// Builds one confined path request with its requested entry name.
    ///
    /// The entry name is the final component of the guest request path, so a
    /// request equal to an authorized prefix still reports that prefix name
    /// in `stat` while the project-root request reports the empty name.
    pub fn try_new_named(
        root: PathBuf,
        relative: RelPath,
        entry_name: String,
    ) -> Result<Self, FsError> {
        if !root.is_absolute() || entry_name.contains('/') || entry_name.contains('\0') {
            return Err(FsError::Denied);
        }
        Ok(Self {
            root,
            relative,
            entry_name,
        })
    }

    /// The absolute scope root.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }

    /// The path below the scope root.
    pub fn relative(&self) -> &RelPath {
        &self.relative
    }

    /// The requested entry name for `stat` and handle metadata.
    pub fn entry_name(&self) -> &str {
        &self.entry_name
    }
}

/// One open asynchronous file handle returned by a provider.
pub trait AsyncFsFile: Send {
    /// Reads at most `max_bytes`, returning empty at EOF.
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, FsError>>;
    /// Writes all `bytes` and returns the written count.
    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, FsError>>;
    /// Seeks and returns the new offset.
    fn seek(&mut self, offset: i64, whence: SeekWhence) -> BoxFuture<'_, Result<u64, FsError>>;
    /// Returns the handle metadata entry.
    fn stat(&mut self) -> BoxFuture<'_, Result<FsEntry, FsError>>;
}

/// Permission-checked filesystem host interface consumed by the engine.
///
/// Requests arrive as guest path strings; an implementation authorizes each
/// operation against declared `fs` resources and enforces confinement on
/// every call.
pub trait AsyncFsHost: Send + Sync {
    /// Opens one file with `mode`.
    fn open(
        &self,
        path: String,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>>;
    /// Reads one directory listing.
    fn read_dir(&self, path: String) -> BoxFuture<'_, Result<DirListing, FsError>>;
    /// Reads one metadata entry.
    fn stat(&self, path: String) -> BoxFuture<'_, Result<FsEntry, FsError>>;
    /// Creates one directory.
    fn mkdir(&self, path: String, parents: bool) -> BoxFuture<'_, Result<(), FsError>>;
    /// Renames one path.
    fn rename(
        &self,
        from: String,
        to: String,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>>;
    /// Removes one path.
    fn remove(
        &self,
        path: String,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>>;
    /// Atomically writes one file and returns its new etag.
    fn write_file(
        &self,
        path: String,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>>;
    /// Reads one file as UTF-8 text.
    fn read_text(&self, path: String) -> BoxFuture<'_, Result<String, FsError>>;
    /// Returns aggregate filesystem usage for the path (FS-69).
    fn statvfs(&self, path: String) -> BoxFuture<'_, Result<FsUsage, FsError>>;
}

/// Raw filesystem provider over already authorized, confined scope paths.
///
/// Implementations enforce root confinement, root-swap rechecks, symlink
/// escape refusal, and denied objects on every call. The permission wrapper
/// authorsizes before reaching this trait.
pub trait RawFsProvider: Send + Sync {
    /// Opens one confined file.
    fn open(
        &self,
        scope: FsScopePath,
        mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>>;
    /// Reads one confined directory listing.
    fn read_dir(&self, scope: FsScopePath) -> BoxFuture<'_, Result<DirListing, FsError>>;
    /// Reads one confined metadata entry.
    fn stat(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsEntry, FsError>>;
    /// Creates one confined directory.
    fn mkdir(&self, scope: FsScopePath, parents: bool) -> BoxFuture<'_, Result<(), FsError>>;
    /// Renames one confined path to another.
    fn rename(
        &self,
        from: FsScopePath,
        to: FsScopePath,
        overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>>;
    /// Removes one confined path.
    fn remove(
        &self,
        scope: FsScopePath,
        mode: RemoveMode,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>>;
    /// Atomically writes one confined file.
    fn write_file(
        &self,
        scope: FsScopePath,
        bytes: Vec<u8>,
        if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>>;
    /// Reads one confined file as UTF-8 text.
    fn read_text(&self, scope: FsScopePath) -> BoxFuture<'_, Result<String, FsError>>;
    /// Returns aggregate filesystem usage for one confined path (FS-69).
    fn statvfs(&self, scope: FsScopePath) -> BoxFuture<'_, Result<FsUsage, FsError>>;
}

/// One open asynchronous outbound TCP stream.
pub trait AsyncTcpStream: Send {
    /// Reads at most `max_bytes`, returning empty at EOF.
    fn read(&mut self, max_bytes: u64) -> BoxFuture<'_, Result<Vec<u8>, NetError>>;
    /// Writes all `bytes` and returns the written count.
    fn write(&mut self, bytes: Vec<u8>) -> BoxFuture<'_, Result<u64, NetError>>;
    /// Shuts down the write half.
    fn shutdown(&mut self) -> BoxFuture<'_, Result<(), NetError>>;
}

/// Permission-checked outbound network host interface consumed by the engine.
pub trait AsyncNetHost: Send + Sync {
    /// Connects to `host:port`.
    fn connect(
        &self,
        host: String,
        port: u16,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncTcpStream>, NetError>>;
}

/// Raw outbound TCP provider over an authorized canonical target.
pub trait RawNetProvider: Send + Sync {
    /// Connects to the authorized target with DNS/rebind/loopback policy.
    fn connect(
        &self,
        target: NetTarget,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncTcpStream>, NetError>>;
}

/// Wasmtime host resource payload for one open `fs-async-host.file`.
pub struct HostFile {
    pub(crate) inner: Option<Box<dyn AsyncFsFile>>,
    pub(crate) mode: OpenMode,
}

impl HostFile {
    pub(crate) fn new(inner: Box<dyn AsyncFsFile>, mode: OpenMode) -> Self {
        Self {
            inner: Some(inner),
            mode,
        }
    }
}

/// Wasmtime host resource payload for one open `net-host.tcp-stream`.
pub struct HostTcpStream {
    pub(crate) inner: Option<Box<dyn AsyncTcpStream>>,
}

impl HostTcpStream {
    pub(crate) fn new(inner: Box<dyn AsyncTcpStream>) -> Self {
        Self { inner: Some(inner) }
    }
}

/// Host capability ports attached to one async runner instance.
pub(crate) struct AsyncHostPorts {
    pub(crate) process: Option<Box<dyn ProcessHost>>,
    pub(crate) fs: Option<Arc<dyn AsyncFsHost>>,
    pub(crate) net: Option<Arc<dyn AsyncNetHost>>,
    pub(crate) timer: Option<Arc<dyn TimerPort>>,
    pub(crate) timer_grant: Option<TimerGrant>,
}

/// Fail-closed filesystem host that refuses every operation with `denied`.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableAsyncFsHost;

impl AsyncFsHost for UnavailableAsyncFsHost {
    fn open(
        &self,
        _path: String,
        _mode: OpenMode,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncFsFile>, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn read_dir(&self, _path: String) -> BoxFuture<'_, Result<DirListing, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn stat(&self, _path: String) -> BoxFuture<'_, Result<FsEntry, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn mkdir(&self, _path: String, _parents: bool) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn rename(
        &self,
        _from: String,
        _to: String,
        _overwrite: bool,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn remove(
        &self,
        _path: String,
        _mode: RemoveMode,
        _if_match: Option<String>,
    ) -> BoxFuture<'_, Result<(), FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn write_file(
        &self,
        _path: String,
        _bytes: Vec<u8>,
        _if_match: Option<String>,
    ) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn read_text(&self, _path: String) -> BoxFuture<'_, Result<String, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }

    fn statvfs(&self, _path: String) -> BoxFuture<'_, Result<FsUsage, FsError>> {
        Box::pin(async { Err(FsError::Denied) })
    }
}

/// Fail-closed network host that refuses every connection with `denied`.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableAsyncNetHost;

impl AsyncNetHost for UnavailableAsyncNetHost {
    fn connect(
        &self,
        _host: String,
        _port: u16,
    ) -> BoxFuture<'_, Result<Box<dyn AsyncTcpStream>, NetError>> {
        Box::pin(async { Err(NetError::Denied) })
    }
}

/// Fail-closed timer host that refuses sleeps with `denied` and reports `0`
/// for clock reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableTimerPort;

impl TimerPort for UnavailableTimerPort {
    fn now_monotonic_ms(&self) -> u64 {
        0
    }

    fn now_wall_ms(&self) -> u64 {
        0
    }

    fn sleep(
        &self,
        _duration_ms: u64,
    ) -> Pin<Box<dyn Future<Output = Result<(), TimerError>> + Send + '_>> {
        Box::pin(async { Err(TimerError::Denied) })
    }
}
