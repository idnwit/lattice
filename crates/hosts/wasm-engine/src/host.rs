//! Narrow host call ports and capability grant sets for 1.1.0 components.

use lattice_wasm_runtime::{PackageVersion, ProcRef, ProcessError, Signal, Size};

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

/// Capability grants of one 1.1.0 runner instance (WR-68).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunnerGrants {
    process: bool,
}

impl RunnerGrants {
    /// Grants no capability import.
    pub const fn none() -> Self {
        Self { process: false }
    }

    /// Grants only the process host interface, used when the manifest
    /// declares at least one spawn template.
    pub const fn process() -> Self {
        Self { process: true }
    }

    /// Returns these grants with the process interface granted.
    pub const fn with_process(self) -> Self {
        Self { process: true }
    }

    /// Whether the process host interface is granted.
    pub const fn allows_process(self) -> bool {
        self.process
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
    /// All three viewer interfaces are granted only to a built-in trusted
    /// manifest at `api` `1.1.0` or newer within major 1.
    pub const fn from_manifest(api_major: u64, api_minor: u64, built_in_trusted: bool) -> Self {
        if built_in_trusted && api_major == 1 && api_minor >= 1 {
            Self::all()
        } else {
            Self::none()
        }
    }

    /// Derives grants from a [`PackageVersion`] under WR-68.
    pub const fn from_version(api: PackageVersion, built_in_trusted: bool) -> Self {
        Self::from_manifest(api.major(), api.minor(), built_in_trusted)
    }
}
