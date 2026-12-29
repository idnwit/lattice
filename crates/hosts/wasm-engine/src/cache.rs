//! Compilation cache wiring (WR-24 performance, no semantics): compiled
//! artifacts are content-addressed on disk so a component compiled once by
//! any process or test is never compiled again. The cache is a pure
//! optimization: resolution or initialization failure degrades to no cache,
//! never to a compile error.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use wasmtime::{Cache, CacheConfig};

/// Resolves the compilation cache directory from explicit environment
/// values, mirroring the data-dir precedence: `LATTICE_CACHE_DIR`, then
/// `$XDG_CACHE_HOME/lattice/wasm` or `~/.cache/lattice/wasm` on Linux, and
/// `~/Library/Caches/lattice/wasm` on macOS. Resolution is explicit, never
/// fabricated: no home means no cache.
fn cache_dir_from_env(
    lattice_cache_dir: Option<&OsStr>,
    xdg_cache_home: Option<&OsStr>,
    home: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(path) = lattice_cache_dir.filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path));
    }
    let home = home.filter(|home| !home.as_os_str().is_empty());
    #[cfg(target_os = "macos")]
    {
        let _ = xdg_cache_home;
        home.map(|home| home.join("Library/Caches/lattice/wasm"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if let Some(path) = xdg_cache_home.filter(|path| !path.is_empty()) {
            Some(PathBuf::from(path).join("lattice/wasm"))
        } else {
            home.map(|home| home.join(".cache/lattice/wasm"))
        }
    }
}

/// A process-wide compilation cache at the resolved directory, or `None`
/// when the directory or the cache itself cannot be initialized. Every
/// failure mode degrades to uncached compilation, so caching never decides
/// whether a component compiles.
pub(crate) fn cache() -> Option<Cache> {
    let directory = cache_dir_from_env(
        std::env::var_os("LATTICE_CACHE_DIR").as_deref(),
        std::env::var_os("XDG_CACHE_HOME").as_deref(),
        std::env::home_dir().as_deref(),
    )?;
    let mut config = CacheConfig::new();
    config.with_directory(directory);
    Cache::new(config).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_explicit_override_wins() {
        let dir = cache_dir_from_env(
            Some(OsStr::new("/tmp/explicit")),
            Some(OsStr::new("/tmp/xdg")),
            Some(Path::new("/tmp/home")),
        );
        assert_eq!(dir, Some(PathBuf::from("/tmp/explicit")));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn xdg_wins_over_the_home_fallback() {
        let dir = cache_dir_from_env(
            None,
            Some(OsStr::new("/tmp/xdg")),
            Some(Path::new("/tmp/home")),
        );
        assert_eq!(dir, Some(PathBuf::from("/tmp/xdg/lattice/wasm")));
    }

    #[test]
    fn an_empty_override_falls_through() {
        let dir = cache_dir_from_env(Some(OsStr::new("")), None, Some(Path::new("/tmp/home")));
        assert_ne!(dir, Some(PathBuf::from("")));
    }

    #[test]
    fn no_home_means_no_cache() {
        assert_eq!(cache_dir_from_env(None, None, None), None);
    }
}
