use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Resolves the node data directory from explicit environment values.
///
/// Precedence is exactly `LATTICE_DATA_DIR`, then platform fallback:
/// `$XDG_DATA_HOME/lattice` or `~/.local/share/lattice` on Linux, and
/// `~/Library/Application Support/lattice` on macOS.
///
/// Inputs are OS strings, so non-UTF8 Unix paths are honored byte-exactly
/// rather than dropped. Resolution is explicit, never fabricated: when the
/// chosen fallback needs a home directory and `home` is absent or empty, the
/// result is `None` rather than a literal relative `~` path that would
/// silently create `./~` in the process working directory.
#[must_use]
pub fn data_dir_from_env(
    lattice_data_dir: Option<&OsStr>,
    xdg_data_home: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(path) = lattice_data_dir.filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let home = home.filter(|home| !home.as_os_str().is_empty());
    #[cfg(target_os = "macos")]
    {
        let _ = xdg_data_home;
        home.map(|home| home.join("Library/Application Support/lattice"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(path) = xdg_data_home.filter(|path| !path.is_empty()) {
            Some(PathBuf::from(path).join("lattice"))
        } else {
            home.map(|home| home.join(".local/share/lattice"))
        }
    }
}

/// Resolves the node data directory from this process environment.
///
/// Environment overrides are read with [`std::env::var_os`], so non-UTF8 Unix
/// override paths are honored byte-exactly. The home input is
/// [`std::env::home_dir`], so a missing or non-UTF8 `HOME` never becomes a
/// literal `~` path: non-UTF8 values are usable as paths, and a home that
/// cannot be resolved at all fails explicitly as `None`.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    data_dir_from_env(
        std::env::var_os("LATTICE_DATA_DIR").as_deref(),
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::home_dir().as_deref(),
    )
}
