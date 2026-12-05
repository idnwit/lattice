//! The deck's key and worker list in `<data dir>/deck` (specs/core/01-connectivity.md, Files).
//!
//! Sync file I/O: call these at start-up or off the hot path; the files are tiny. The deck
//! GUI calls [`DeckFiles::save_workers`] on its engine thread once per pairing: a short
//! block, accepted because this crate picks no executor.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use lattice_key::{NodeKey, SecretKeyBytes};

use crate::pair::PairedWorker;
use crate::settings::{DeckSettings, Scope, Setting, write_setting};
use crate::workers::WorkerList;

/// The deck's files: `<data dir>/deck/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeckFiles {
    dir: PathBuf,
}

impl DeckFiles {
    /// The deck dir at `dir`, `<data dir>/deck` (created with mode 0700). The binaries
    /// resolve the data dir (specs/core/01-connectivity.md, Files): it depends on the OS.
    ///
    /// # Errors
    ///
    /// The dir cannot be created.
    pub fn at(dir: PathBuf) -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        Ok(Self { dir })
    }

    /// `deck/node.key`, created on first use (mode 0600).
    ///
    /// # Errors
    ///
    /// The file cannot be read or created.
    pub fn node_key(&self) -> std::io::Result<NodeKey> {
        load_or_create_key(&self.dir.join("node.key"))
    }

    /// The worker list; empty when the file does not exist yet. The relay id of an M2.9
    /// line is dropped (specs/features/settings.md, rule 31b; D65).
    ///
    /// # Errors
    ///
    /// The file exists but cannot be read.
    pub fn workers(&self) -> std::io::Result<WorkerList> {
        let text = match std::fs::read_to_string(self.workers_path()) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(WorkerList::default()),
            Err(e) => return Err(e),
        };
        Ok(WorkerList::parse(&text))
    }

    /// Writes the worker list durably with `lattice_files::write_atomic`: a unique temporary
    /// file, synced, renamed over the old one, then the dir synced (specs/core/01-connectivity.md,
    /// Files). The deck is the only writer: the binary holds the `flock` on `deck/`
    /// (specs/core/00-system-model.md, rule 2).
    ///
    /// # Errors
    ///
    /// The file cannot be written.
    pub fn save_workers(&self, list: &WorkerList) -> std::io::Result<()> {
        lattice_files::write_atomic(&self.workers_path(), list.to_text().as_bytes())
    }

    /// Adds `worker` to the saved list, replacing a line with the same NodeId (rule 9).
    ///
    /// # Errors
    ///
    /// The file cannot be read or written.
    pub fn add_worker(&self, worker: &PairedWorker) -> std::io::Result<()> {
        let mut list = self.workers()?;
        list.add(worker.clone());
        self.save_workers(&list)
    }

    fn workers_path(&self) -> PathBuf {
        self.dir.join("workers")
    }

    /// The Connectivity settings from `deck/settings.toml` (specs/features/settings.md, rule 29a).
    /// A missing file gives the defaults; an unreadable or invalid one is logged and gives
    /// the defaults too (rule 29b).
    pub fn settings(&self) -> DeckSettings {
        let text = match self.settings_text() {
            Ok(text) => text,
            Err(e) => {
                tracing::warn!(kind = %e.kind(), code = "settings.io", "settings not read");
                return DeckSettings::default();
            }
        };
        DeckSettings::parse(&text).unwrap_or_else(|e| {
            tracing::warn!(code = e.code(), "settings not applied");
            DeckSettings::default()
        })
    }

    /// Writes an editor value to `scope` of `deck/settings.toml` (specs/features/settings.md, rule
    /// 29c), keeping every other line. A write that changes nothing writes nothing.
    ///
    /// # Errors
    ///
    /// The file cannot be read or written, does not parse, or holds the key in a form this
    /// edit cannot change (`InvalidData`, with the [`crate::SettingsError`] code): it is then left
    /// as it is.
    pub fn write_setting(&self, scope: Scope, value: &Setting) -> std::io::Result<()> {
        let _serial = self.settings_lock()?;
        let text = self.settings_text()?;
        let out = write_setting(&text, scope, value)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.code()))?;
        if out == text {
            return Ok(());
        }
        lattice_files::write_atomic(&self.dir.join("settings.toml"), out.as_bytes())
    }

    /// Held by every write to `deck/settings.toml` for its read-modify-write, so writes from
    /// any thread of the deck never lose one another (specs/core/01-connectivity.md, Files).
    fn settings_lock(&self) -> std::io::Result<lattice_files::FileLock> {
        lattice_files::FileLock::exclusive(&self.dir.join(".settings.toml.lock"))
    }

    /// The settings text; empty when the file does not exist.
    fn settings_text(&self) -> std::io::Result<String> {
        match std::fs::read_to_string(self.dir.join("settings.toml")) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(e),
        }
    }
}

/// Reads the node key, or creates it with mode 0600 on first run. Never logs the bytes.
fn load_or_create_key(path: &Path) -> std::io::Result<NodeKey> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut bytes = [0u8; 32];
    match std::fs::File::open(path) {
        Ok(mut f) => f.read_exact(&mut bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?
                .write_all(&bytes)?;
        }
        Err(e) => return Err(e),
    }
    Ok(NodeKey::from_secret(SecretKeyBytes::new(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lattice_sync_proto::HostPort;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lattice-deck-{name}-{}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        dir
    }

    #[test]
    fn the_node_key_is_created_once_then_reloaded() {
        let dir = scratch("key");
        let files = DeckFiles::at(dir.clone()).unwrap();
        let first = files.node_key().unwrap().node_id();
        assert_eq!(files.node_key().unwrap().node_id(), first);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("node.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_default_without_a_file() {
        let dir = scratch("settings");
        let files = DeckFiles::at(dir.clone()).unwrap();
        assert_eq!(
            files.settings(),
            DeckSettings::default(),
            "no file: defaults"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/features/settings.md, rule 6: an editor write reaches the file and reads back; an
    /// unparsable file stays as it is.
    #[test]
    fn an_editor_write_reaches_settings_toml_and_reads_back() {
        let dir = scratch("editor");
        let files = DeckFiles::at(dir.clone()).unwrap();
        files
            .write_setting(Scope::User, &Setting::Direct(false))
            .unwrap();
        assert!(!files.settings().direct());
        std::fs::write(dir.join("settings.toml"), "x = = 1").unwrap();
        let err = files
            .write_setting(Scope::User, &Setting::Direct(true))
            .unwrap_err();
        assert_eq!(err.to_string(), "settings.parse");
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.toml")).unwrap(),
            "x = = 1"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// specs/core/01-connectivity.md › Files: the deck serializes its writes to `settings.toml`.
    /// Editor writes from two threads at once leave one valid file and no temporary file.
    #[test]
    fn concurrent_settings_writes_leave_a_valid_file() {
        const N: usize = 20;
        let dir = scratch("concurrent");
        let files = DeckFiles::at(dir.clone()).unwrap();
        let device = {
            let files = files.clone();
            std::thread::spawn(move || {
                for i in 0..N {
                    let value = Setting::Direct(i % 3 == 0);
                    files.write_setting(Scope::Device, &value).unwrap();
                }
            })
        };
        for i in 0..N {
            let value = Setting::Direct(i % 2 == 1);
            files.write_setting(Scope::User, &value).unwrap();
        }
        device.join().unwrap();
        let text = std::fs::read_to_string(dir.join("settings.toml")).unwrap();
        assert!(DeckSettings::parse(&text).is_ok(), "text={text}");
        assert!(
            std::fs::read_dir(&dir).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// D65, specs/features/settings.md, rule 31b: the relay id of an M2.9 line is dropped and seeds
    /// nothing.
    #[test]
    fn an_m2_9_relay_id_is_dropped() {
        let dir = scratch("seed");
        let files = DeckFiles::at(dir.clone()).unwrap();
        let id = |seed| NodeKey::from_secret(SecretKeyBytes::new([seed; 32])).node_id();
        let relay: HostPort = "relay.example.com:7400".parse().unwrap();
        let text = format!("{} udp://{}@{relay} gpu-02\n", id(2), id(9));
        std::fs::write(dir.join("workers"), text).unwrap();
        let list = files.workers().unwrap();
        assert_eq!(list.workers().len(), 1);
        assert_eq!(list.workers()[0].contact.at(), &relay);
        assert_eq!(files.settings(), DeckSettings::default(), "no pin written");
        assert!(!dir.join("settings.toml").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_worker_list_survives_a_reload() {
        let dir = scratch("workers");
        let files = DeckFiles::at(dir.clone()).unwrap();
        assert!(files.workers().unwrap().workers().is_empty());
        let mut list = WorkerList::default();
        let id = files.node_key().unwrap().node_id();
        list.add(PairedWorker {
            contact: lattice_sync_proto::Contact::new(id, "10.0.0.2:7441".parse().unwrap()),
            name: "build-01".to_owned(),
        });
        files.save_workers(&list).unwrap();
        assert_eq!(DeckFiles::at(dir.clone()).unwrap().workers().unwrap(), list);
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !names.iter().any(|n| n.ends_with(".tmp")),
            "names={names:?}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
