//! File names and paths in the `worker/` dir (specs/core/00-system-model.md, rule 3;
//! specs/features/settings.md, rule 32). The dir lock and atomic writes live in `lattice-files`.

use std::path::{Path, PathBuf};

/// File name of the control socket in `worker/` (specs/core/00-system-model.md, rule 3).
pub const SOCKET_FILE: &str = "latticed.sock";

/// Overrides the config file path (specs/features/settings.md, rule 32).
pub const CONFIG_ENV: &str = "LATTICE_CONFIG";

/// The config file: `override_path` (the value of [`CONFIG_ENV`]), else
/// `<worker dir>/config.toml`.
pub fn config_path(worker: &Path, override_path: Option<std::ffi::OsString>) -> PathBuf {
    override_path.map_or_else(|| worker.join("config.toml"), PathBuf::from)
}
