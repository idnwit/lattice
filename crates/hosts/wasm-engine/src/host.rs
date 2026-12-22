//! Narrow host call ports and capability grant sets for 1.1.0 components.

use lattice_wasm_runtime::{
    DirListing, FsEntry, FsError, PackageVersion, ProcRef, ProcessError, RelPath, Signal, Size,
};

/// Transaction mode in which the engine starts one runner process host
/// transaction (WH-56, WH-65).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum ProcessTransactionMode {
    /// Live transaction: record calls and reserve `ProcRef`s; execute effects
    /// in call order only on commit.
    Live,
    /// Journal replay: map spawn calls to daemon records, drop write/resize/
    /// signal, record finish without executing it, and apply it on commit.
    Replay,
    /// Read-only query discard path: reserve and return results without
    /// executing daemon effects; the engine always aborts this transaction.
    Discard,
}

/// Process host call port routed from a granted 1.1.0 runner's
/// `process-host` imports (WR-68, PR-44, PR-48, WH-56, WH-57, PR-64, PR-65).
///
/// The engine brackets each `init`, `intent`, `init_replay`/`process-event`,
/// and `query` export with [`ProcessHost::begin_transaction`] and exactly one
/// of [`ProcessHost::commit_transaction`] or
/// [`ProcessHost::abort_transaction`]. Call operations during an active
/// transaction record effects and reserve the `ProcRef` returned by `spawn`
/// (PR-64); they never execute daemon effects. Commit executes pending
/// effects in call order; abort discards pending effects and releases every
/// reservation.
pub trait ProcessHost: Send {
    /// Begins one transaction in `mode`.
    fn begin_transaction(&mut self, _mode: ProcessTransactionMode) {}
    /// Marks the active transaction as a `process-event`, whose writes leave
    /// room for typed input (PR-45).
    fn reserve_input(&mut self) {}
    /// Adds a `process.spawn` call to the active transaction and reserves its
    /// `ProcRef`.
    fn spawn(&mut self, template: &str, size: Size) -> Result<ProcRef, ProcessError>;
    /// Adds a `process.write` call to the active transaction.
    fn write(&mut self, proc: ProcRef, bytes: &[u8]) -> Result<(), ProcessError>;
    /// Adds a `process.resize` call to the active transaction.
    fn resize(&mut self, proc: ProcRef, size: Size) -> Result<(), ProcessError>;
    /// Adds a `process.signal` call to the active transaction.
    fn signal(&mut self, proc: ProcRef, signal: Signal) -> Result<(), ProcessError>;
    /// Adds a `process.finish` call to the active transaction.
    fn finish(&mut self) -> Result<(), ProcessError>;
    /// Executes pending effects in call order after a successful commit.
    ///
    /// # Errors
    ///
    /// The first daemon failure; the host must never retry it (PR-65).
    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        Ok(())
    }
    /// Discards pending effects and releases every transaction reservation.
    fn abort_transaction(&mut self) {}
    /// Whether the last committed transaction recorded a `process.finish`
    /// effect (PR-50, WH-57).
    fn take_finish_committed(&mut self) -> bool {
        false
    }
}

impl<T: ProcessHost + ?Sized> ProcessHost for Box<T> {
    fn begin_transaction(&mut self, mode: ProcessTransactionMode) {
        (**self).begin_transaction(mode);
    }

    fn reserve_input(&mut self) {
        (**self).reserve_input();
    }

    fn spawn(&mut self, template: &str, size: Size) -> Result<ProcRef, ProcessError> {
        (**self).spawn(template, size)
    }

    fn write(&mut self, proc: ProcRef, bytes: &[u8]) -> Result<(), ProcessError> {
        (**self).write(proc, bytes)
    }

    fn resize(&mut self, proc: ProcRef, size: Size) -> Result<(), ProcessError> {
        (**self).resize(proc, size)
    }

    fn signal(&mut self, proc: ProcRef, signal: Signal) -> Result<(), ProcessError> {
        (**self).signal(proc, signal)
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        (**self).finish()
    }

    fn commit_transaction(&mut self) -> Result<(), ProcessError> {
        (**self).commit_transaction()
    }

    fn abort_transaction(&mut self) {
        (**self).abort_transaction();
    }

    fn take_finish_committed(&mut self) -> bool {
        (**self).take_finish_committed()
    }
}

/// Placeholder process host that refuses every call until a daemon-backed
/// port is wired by the host runtime.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableProcessHost;

impl ProcessHost for UnavailableProcessHost {
    fn spawn(&mut self, _template: &str, _size: Size) -> Result<ProcRef, ProcessError> {
        Err(ProcessError::SpawnFailed)
    }

    fn write(&mut self, _proc: ProcRef, _bytes: &[u8]) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn resize(&mut self, _proc: ProcRef, _size: Size) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn signal(&mut self, _proc: ProcRef, _signal: Signal) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }

    fn finish(&mut self) -> Result<(), ProcessError> {
        Err(ProcessError::ProcessGone)
    }
}

/// Viewer host call port routed from a granted 1.1.0 viewer's settings,
/// effects, and query host imports (ST-38, EF-25, WH-67).
pub trait ViewerHost {
    /// Returns the viewer's canonical `SettingsSnapshot` bytes.
    ///
    /// The engine enforces only the `MAX_SETTINGS_SNAPSHOT_BYTES` ABI bound;
    /// the deck host validates canonical `SettingsSnapshot` content before
    /// serving it (ST-37).
    fn settings_snapshot(&mut self) -> Vec<u8>;
    /// Accepts one validated effect call.
    fn effect(&mut self, method: &str, payload: &[u8]) -> Result<(), String>;
    /// Queues one validated read-only query call.
    fn query(&mut self, method: &str, payload: &[u8]) -> Result<(), String>;
    /// Replaces the cached settings snapshot bytes for future
    /// `settings-changed` calls; returns whether the canonical bytes changed
    /// (ST-39).
    fn replace_settings_snapshot(&mut self, _snapshot: Vec<u8>) -> bool {
        false
    }
}

/// 1.2.0 runner read-only filesystem host call port (WR-72, WH-71 to WH-78).
///
/// Calls are synchronous and side-effect free. The port receives validated
/// `RelPath` values and returns validated typed entries, listings, and text,
/// or a typed [`FsError`].
pub trait FsReadHost: Send {
    /// Returns the sorted listing of one project-relative directory.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    fn read_dir(&mut self, path: &RelPath) -> Result<DirListing, FsError>;
    /// Returns one path's metadata entry.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    fn stat(&mut self, path: &RelPath) -> Result<FsEntry, FsError>;
    /// Returns one project-relative file as UTF-8 text.
    ///
    /// # Errors
    ///
    /// The typed [`FsError`] for the refusal or filesystem failure.
    fn read_text(&mut self, path: &RelPath) -> Result<String, FsError>;
}

impl<T: FsReadHost + ?Sized> FsReadHost for Box<T> {
    fn read_dir(&mut self, path: &RelPath) -> Result<DirListing, FsError> {
        (**self).read_dir(path)
    }

    fn stat(&mut self, path: &RelPath) -> Result<FsEntry, FsError> {
        (**self).stat(path)
    }

    fn read_text(&mut self, path: &RelPath) -> Result<String, FsError> {
        (**self).read_text(path)
    }
}

/// Adapter implementing [`FsReadHost`] over three closures.
///
/// A filesystem adapter in another crate uses this to supply the port
/// without an `implements` dependency edge on the engine crate.
pub struct ClosureFsReadHost<D, S, T> {
    read_dir: D,
    stat: S,
    read_text: T,
}

impl<D, S, T> ClosureFsReadHost<D, S, T>
where
    D: FnMut(&RelPath) -> Result<DirListing, FsError> + Send,
    S: FnMut(&RelPath) -> Result<FsEntry, FsError> + Send,
    T: FnMut(&RelPath) -> Result<String, FsError> + Send,
{
    /// Builds the adapter from the three FS host call closures.
    pub fn new(read_dir: D, stat: S, read_text: T) -> Self {
        Self {
            read_dir,
            stat,
            read_text,
        }
    }
}

impl<D, S, T> FsReadHost for ClosureFsReadHost<D, S, T>
where
    D: FnMut(&RelPath) -> Result<DirListing, FsError> + Send,
    S: FnMut(&RelPath) -> Result<FsEntry, FsError> + Send,
    T: FnMut(&RelPath) -> Result<String, FsError> + Send,
{
    fn read_dir(&mut self, path: &RelPath) -> Result<DirListing, FsError> {
        (self.read_dir)(path)
    }

    fn stat(&mut self, path: &RelPath) -> Result<FsEntry, FsError> {
        (self.stat)(path)
    }

    fn read_text(&mut self, path: &RelPath) -> Result<String, FsError> {
        (self.read_text)(path)
    }
}

/// Placeholder FS host that refuses every call with `denied`.
#[derive(Clone, Copy, Debug, Default)]
pub struct UnavailableFsReadHost;

impl FsReadHost for UnavailableFsReadHost {
    fn read_dir(&mut self, _path: &RelPath) -> Result<DirListing, FsError> {
        Err(FsError::Denied)
    }

    fn stat(&mut self, _path: &RelPath) -> Result<FsEntry, FsError> {
        Err(FsError::Denied)
    }

    fn read_text(&mut self, _path: &RelPath) -> Result<String, FsError> {
        Err(FsError::Denied)
    }
}

/// Capability grants of one 1.1.0+ runner instance (WR-68).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunnerGrants {
    process: bool,
    fs_read: bool,
}

impl RunnerGrants {
    /// Grants no capability import.
    pub const fn none() -> Self {
        Self {
            process: false,
            fs_read: false,
        }
    }

    /// Grants only the process host interface, used when the manifest
    /// declares at least one spawn template.
    pub const fn process() -> Self {
        Self {
            process: true,
            fs_read: false,
        }
    }

    /// Grants only the read-only filesystem host interface.
    pub const fn fs_read() -> Self {
        Self {
            process: false,
            fs_read: true,
        }
    }

    /// Returns these grants with the process interface granted.
    pub const fn with_process(mut self) -> Self {
        self.process = true;
        self
    }

    /// Returns these grants with the read-only filesystem interface granted.
    pub const fn with_fs_read(mut self) -> Self {
        self.fs_read = true;
        self
    }

    /// Whether the process host interface is granted.
    pub const fn allows_process(self) -> bool {
        self.process
    }

    /// Whether the read-only filesystem host interface is granted.
    pub const fn allows_fs_read(self) -> bool {
        self.fs_read
    }

    /// Derives runner grants from manifest facts under WR-68.
    ///
    /// Process capability is granted only to a built-in trusted manifest at
    /// `api` `1.1.0` or newer within major 1 that declares at least one
    /// spawn template.
    pub const fn from_manifest(
        api_major: u64,
        api_minor: u64,
        spawn_templates: usize,
        built_in_trusted: bool,
    ) -> Self {
        let v1_1 = api_major == 1 && api_minor >= 1;
        Self {
            process: built_in_trusted && v1_1 && spawn_templates > 0,
            fs_read: false,
        }
    }

    /// Derives runner grants including 1.2.0 `fs-read` declarations under
    /// WR-68.
    pub const fn from_manifest_with_fs(
        api_major: u64,
        api_minor: u64,
        spawn_templates: usize,
        fs_read_resources: usize,
        built_in_trusted: bool,
    ) -> Self {
        let base = Self::from_manifest(api_major, api_minor, spawn_templates, built_in_trusted);
        Self {
            process: base.process,
            fs_read: built_in_trusted && api_major == 1 && api_minor >= 2 && fs_read_resources > 0,
        }
    }

    /// Derives grants from a [`PackageVersion`] and manifest facts under
    /// WR-68.
    pub const fn from_version(
        api: PackageVersion,
        spawn_templates: usize,
        built_in_trusted: bool,
    ) -> Self {
        Self::from_manifest(api.major(), api.minor(), spawn_templates, built_in_trusted)
    }

    /// Derives grants including 1.2.0 `fs-read` declarations from a
    /// [`PackageVersion`].
    pub const fn from_version_with_fs(
        api: PackageVersion,
        spawn_templates: usize,
        fs_read_resources: usize,
        built_in_trusted: bool,
    ) -> Self {
        Self::from_manifest_with_fs(
            api.major(),
            api.minor(),
            spawn_templates,
            fs_read_resources,
            built_in_trusted,
        )
    }
}

/// Capability grants of one 1.1.0 viewer instance (WR-68, EF-27).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewerGrants {
    settings: bool,
    effects: bool,
    query: bool,
}

impl ViewerGrants {
    /// Grants no capability import.
    pub const fn none() -> Self {
        Self {
            settings: false,
            effects: false,
            query: false,
        }
    }

    /// Grants all three 1.1.0 viewer interfaces, the built-in trusted set.
    pub const fn all() -> Self {
        Self {
            settings: true,
            effects: true,
            query: true,
        }
    }

    /// Alias of [`ViewerGrants::all`] for the built-in trusted grant.
    pub const fn trusted() -> Self {
        Self::all()
    }

    /// Grants the settings host interface.
    pub const fn settings(mut self) -> Self {
        self.settings = true;
        self
    }

    /// Grants the effects host interface.
    pub const fn effects(mut self) -> Self {
        self.effects = true;
        self
    }

    /// Grants the query host interface.
    pub const fn query(mut self) -> Self {
        self.query = true;
        self
    }

    /// Whether the settings host interface is granted.
    pub const fn allows_settings(self) -> bool {
        self.settings
    }

    /// Whether the effects host interface is granted.
    pub const fn allows_effects(self) -> bool {
        self.effects
    }

    /// Whether the query host interface is granted.
    pub const fn allows_query(self) -> bool {
        self.query
    }

    /// Derives viewer grants from manifest facts under WR-68 and EF-27.
    ///
    /// For a built-in trusted manifest within major 1 (`api >= 1.1.0`),
    /// `settings-host` is granted only when `settings_decls > 0`, `query-host`
    /// is granted only when `queries > 0`, and `effects-host` is granted for
    /// `1.1.0` through `1.3.0` (requiring `1.4.0` manifest declarations later).
    pub const fn from_manifest(
        api_major: u64,
        api_minor: u64,
        settings_decls: usize,
        queries: usize,
        built_in_trusted: bool,
    ) -> Self {
        let v1_1 = built_in_trusted && api_major == 1 && api_minor >= 1;
        Self {
            settings: v1_1 && settings_decls > 0,
            effects: v1_1 && api_minor <= 3,
            query: v1_1 && queries > 0,
        }
    }

    /// Derives grants from a [`PackageVersion`] and manifest facts under
    /// WR-68 and EF-27.
    pub const fn from_version(
        api: PackageVersion,
        settings_decls: usize,
        queries: usize,
        built_in_trusted: bool,
    ) -> Self {
        Self::from_manifest(
            api.major(),
            api.minor(),
            settings_decls,
            queries,
            built_in_trusted,
        )
    }
}
