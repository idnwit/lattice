//! `worker/config.toml`, owned by `latticed` (specs/10-settings.md, Worker config).
//!
//! `latticed` is the only writer while it runs (rule 34): every write holds the store's
//! mutex and the `worker/` dir lock. The file is polled for changes (rule 35); a bad edit
//! keeps the last valid values (rule 36).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anyhow::Context;
use lattice_control::{
    ConfigError, ConfigFile, Entry, Key, Layers, Reply, Request, Resolved, file_hash,
};
use lattice_files::{DirLock, read_or_empty};
use lattice_key::NodeId;
use lattice_sync_proto::HostPort;
use tokio::sync::watch;

/// How often the file is checked for changes. TBD: the spec sets no reload latency
/// (specs/10-settings.md, rule 35). Is 1 s right?
pub(crate) const CONFIG_POLL: Duration = Duration::from_secs(1);

/// `$LATTICE_CONFIG`, else `<worker dir>/config.toml` (rule 32).
pub(crate) fn config_path(worker: &Path) -> PathBuf {
    lattice_control::config_path(worker, std::env::var_os(lattice_control::CONFIG_ENV))
}

/// The config file, its resolution, and the dir lock that makes `latticed` its only writer.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
)]
#[derive(Debug)]
pub(crate) struct ConfigStore {
    path: PathBuf,
    layers: Layers,
    lock: DirLock,
    /// Hash of the file bytes last read: the watcher skips an unchanged file.
    seen: Mutex<[u8; 32]>,
    resolved: watch::Sender<Resolved>,
}

impl ConfigStore {
    /// Reads and resolves the file. A file that fails to parse or validate fails the
    /// start with its code (rule 36).
    #[expect(
        clippy::disallowed_types,
        reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
    )]
    pub(crate) fn load(path: PathBuf, layers: Layers, lock: DirLock) -> anyhow::Result<Self> {
        let bytes = read_or_empty(&path).with_context(|| format!("read {}", path.display()))?;
        let file = parse(&bytes).map_err(|e| anyhow::anyhow!("{e}: {}", path.display()))?;
        let resolved = layers.resolve(&file);
        Ok(Self {
            path,
            layers,
            lock,
            seen: Mutex::new(file_hash(&bytes)),
            resolved: watch::Sender::new(resolved),
        })
    }

    /// The resolved config now.
    pub(crate) fn current(&self) -> Resolved {
        self.resolved.borrow().clone()
    }

    /// Notified on each change of the resolved config.
    pub(crate) fn subscribe(&self) -> watch::Receiver<Resolved> {
        self.resolved.subscribe()
    }

    /// Answers one control request (specs/11-control-socket.md, Messages). Blocking: call
    /// it off the async workers.
    pub(crate) fn handle(&self, req: Request) -> Reply {
        let result = match req {
            Request::ConfigList => Ok(self.current().entries().to_vec()),
            Request::ConfigGet { key } => self.entry(&key),
            Request::ConfigSet { key, value } => self.edit(&key, |f, k| f.set(k, &value)),
            Request::ConfigReset { key } => self.edit(&key, |f, k| {
                f.reset(k);
                Ok(())
            }),
            Request::ConfigReplace { toml, base_hash } => self.replace(&toml, &base_hash),
            // Pairing over the socket lands with D53 (ROADMAP M2.9).
            Request::AddDeck { .. } => return Reply::failed("control.unsupported"),
        };
        match result {
            Ok(entries) => Reply::Config { entries },
            Err(e) => {
                tracing::info!(code = e.code(), "config request refused");
                Reply::failed(e.code())
            }
        }
    }

    fn entry(&self, key: &str) -> Result<Vec<Entry>, ConfigError> {
        let key: Key = key.parse()?;
        Ok(self.current().entry(key).cloned().into_iter().collect())
    }

    /// Reads the file, changes `key`, writes it back, and applies it.
    fn edit(
        &self,
        key: &str,
        change: impl FnOnce(&mut ConfigFile, Key) -> Result<(), ConfigError>,
    ) -> Result<Vec<Entry>, ConfigError> {
        let key: Key = key.parse()?;
        let mut seen = lock(&self.seen);
        let mut file = parse(&self.read()?)?;
        change(&mut file, key)?;
        let text = file.to_toml();
        self.write(&mut seen, text.as_bytes())?;
        self.apply(&file);
        Ok(self.current().entry(key).cloned().into_iter().collect())
    }

    /// `ConfigReplace`: only when the file still hashes to `base_hash` and `toml` is valid.
    fn replace(&self, toml: &str, base_hash: &[u8; 32]) -> Result<Vec<Entry>, ConfigError> {
        let mut seen = lock(&self.seen);
        if file_hash(&self.read()?) != *base_hash {
            return Err(ConfigError::Conflict);
        }
        let file = ConfigFile::parse(toml)?;
        self.write(&mut seen, toml.as_bytes())?;
        self.apply(&file);
        Ok(self.current().entries().to_vec())
    }

    /// Writes `relay.id` and `relay.pinned_for` after the first contact with the relay at
    /// `at` showed `id` (specs/10-settings.md, rule 39). Blocking: call it off the async
    /// workers.
    ///
    /// Decided on the file as it is now, under the write lock: only while the resolved
    /// relay is still `at` with no id (`RelayPlan::pin_on_first_contact`). So an explicit
    /// id or an existing pin is never overwritten (rule 38), and a pin learned for a relay
    /// the config left since is dropped. Returns whether the pin was written.
    pub(crate) fn pin_first_contact(&self, at: &HostPort, id: NodeId) -> Result<bool, ConfigError> {
        let mut seen = lock(&self.seen);
        let mut file = parse(&self.read()?)?;
        let plan = self.layers.resolve(&file).relay().clone();
        let Some(pin) = plan.pin_on_first_contact(id) else {
            return Ok(false);
        };
        if pin.pinned_for() != at {
            return Ok(false);
        }
        file.set(Key::RelayId, &pin.id().to_string())?;
        file.set(Key::RelayPinnedFor, &pin.pinned_for().to_string())?;
        self.write(&mut seen, file.to_toml().as_bytes())?;
        self.apply(&file);
        Ok(true)
    }

    /// Re-reads the file when it changed (rule 35). A bad file keeps the last valid
    /// values and logs its code (rule 36).
    pub(crate) fn reload(&self) {
        let mut seen = lock(&self.seen);
        let bytes = match self.read() {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::warn!(code = e.code(), path = %self.path.display(), "config not read");
                return;
            }
        };
        let hash = file_hash(&bytes);
        if hash == *seen {
            return;
        }
        *seen = hash;
        match parse(&bytes) {
            Ok(file) => {
                tracing::info!(path = %self.path.display(), "config reloaded");
                self.apply(&file);
            }
            Err(e) => tracing::warn!(
                code = e.code(),
                error = %e,
                "config change refused: keeping the last valid values"
            ),
        }
    }

    fn read(&self) -> Result<Vec<u8>, ConfigError> {
        read_or_empty(&self.path).map_err(|e| ConfigError::Io(e.to_string()))
    }

    fn write(&self, seen: &mut [u8; 32], bytes: &[u8]) -> Result<(), ConfigError> {
        self.lock
            .write_atomic(&self.path, bytes)
            .map_err(|e| ConfigError::Io(e.to_string()))?;
        *seen = file_hash(bytes);
        Ok(())
    }

    fn apply(&self, file: &ConfigFile) {
        let next = self.layers.resolve(file);
        self.resolved.send_if_modified(|now| {
            let changed = *now != next;
            *now = next;
            changed
        });
    }
}

/// Parses file bytes; they must be UTF-8 TOML.
fn parse(bytes: &[u8]) -> Result<ConfigFile, ConfigError> {
    let text = std::str::from_utf8(bytes).map_err(|e| ConfigError::Parse(e.to_string()))?;
    ConfigFile::parse(text)
}

/// Locks `m`. Poisoning is ignored: the guarded hash is always a whole value.
#[expect(
    clippy::disallowed_types,
    reason = "TBD: removed by M2.15 step 4 (architecture.md, Lock exceptions)"
)]
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
