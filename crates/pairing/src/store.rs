use crate::config::Config;
use crate::error::{PairingError, Result};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The node configuration filename.
pub const CONFIG_FILE: &str = "config.toml";

fn config_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CONFIG_FILE)
}

/// Loads and validates `config.toml` from a node data directory.
///
/// A missing, unreadable, malformed, or schema-violating file prevents startup.
///
/// # Errors
/// `config.io` for filesystem failure; `config.parse` or `config.duplicate`
/// for content failure.
pub fn load_config(data_dir: &Path) -> Result<Config> {
    let path = config_path(data_dir);
    let text = fs::read_to_string(&path)
        .map_err(|source| PairingError::config_io(path.clone(), source))?;
    Config::parse(&text)
}

/// Atomically persists `config.toml` in a node data directory.
///
/// The replacement is fully written and fsynced in a temporary file in the same
/// directory, then renamed over the old file. If writing or renaming fails, the
/// old configuration is left untouched and the temporary file is removed where
/// possible.
///
/// # Errors
/// Returns `config.io` when directory creation, writing, syncing, or renaming fails.
pub fn save_config(data_dir: &Path, config: &Config) -> Result<()> {
    config.validate()?;
    let text = config.to_toml()?;
    write_atomic(data_dir, CONFIG_FILE, text.as_bytes())
        .map_err(|(path, source)| PairingError::config_io(path, source))
}

/// Upserts one validated pin and atomically persists the updated configuration.
///
/// Returns whether an existing pin was replaced. The candidate configuration
/// is fully validated, serialized, and atomically persisted before the
/// in-memory configuration changes at all: a failed write leaves memory and
/// disk exactly as they were, never diverged.
///
/// # Errors
/// Returns `config.parse` when the pin is unusable for the local role and
/// `config.io` when the atomic write fails. In both cases the in-memory
/// configuration is unchanged.
pub fn upsert_and_save_config(
    data_dir: &Path,
    config: &mut Config,
    pin: crate::config::PeerPin,
) -> Result<bool> {
    let mut candidate = config.clone();
    let replaced = candidate.upsert_peer(pin)?;
    candidate.validate()?;
    let text = candidate.to_toml()?;
    write_atomic(data_dir, CONFIG_FILE, text.as_bytes())
        .map_err(|(path, source)| PairingError::config_io(path, source))?;
    *config = candidate;
    Ok(replaced)
}

/// Atomically replaces `file_name` in `directory`, creating the directory.
///
/// # Errors
///
/// The failing path and its I/O error; the old file is then left untouched.
pub fn write_atomic(
    directory: &Path,
    file_name: &str,
    bytes: &[u8],
) -> std::result::Result<(), (PathBuf, std::io::Error)> {
    fs::create_dir_all(directory).map_err(|source| (directory.to_path_buf(), source))?;
    let target = directory.join(file_name);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let mut collision_error = None;
    for unique in 0_u8..=100 {
        let temp = directory.join(format!(
            ".{file_name}.tmp.{}.{stamp}.{unique}",
            std::process::id()
        ));
        let outcome = write_temp_then_rename(&temp, &target, directory, bytes);
        match outcome {
            Ok(()) => return Ok(()),
            Err(source) if source.kind() == std::io::ErrorKind::AlreadyExists => {
                collision_error = Some(source);
            }
            Err(source) => {
                let _ignored = fs::remove_file(&temp);
                return Err((target, source));
            }
        }
    }
    Err((
        target,
        collision_error
            .unwrap_or_else(|| std::io::Error::other("too many temporary-file collisions")),
    ))
}

fn write_temp_then_rename(
    temp: &Path,
    target: &Path,
    directory: &Path,
    bytes: &[u8],
) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, target)?;
    if let Ok(dir) = File::open(directory) {
        let _ignored = dir.sync_all();
    }
    Ok(())
}
