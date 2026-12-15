//! Worker runtime-dir and default `latticed-proc` socket path resolution.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Runtime directory name under an absolute `XDG_RUNTIME_DIR`.
const RUNTIME_APP_DIR: &str = "lattice";

/// Default socket file name inside the runtime directory.
const DEFAULT_SOCKET_NAME: &str = "proc.sock";

/// Runtime dir per LP-8 from an explicit XDG value: `$XDG_RUNTIME_DIR/lattice`
/// when `xdg` is absolute, otherwise `<data_dir>/run`.
pub fn runtime_dir(data_dir: &Path, xdg_runtime_dir: Option<&OsStr>) -> PathBuf {
    if let Some(xdg) = xdg_runtime_dir {
        let path = Path::new(xdg);
        if path.is_absolute() {
            return path.join(RUNTIME_APP_DIR);
        }
    }
    data_dir.join("run")
}

/// Socket path inside `runtime_dir`: `<runtime_dir>/proc.sock`.
pub fn socket_in_runtime_dir(runtime_dir: &Path) -> PathBuf {
    runtime_dir.join(DEFAULT_SOCKET_NAME)
}

/// Default worker daemon socket path per LP-8, reading `XDG_RUNTIME_DIR`
/// from the process environment.
pub fn default_socket_path(data_dir: &Path) -> PathBuf {
    let xdg = std::env::var_os("XDG_RUNTIME_DIR");
    socket_in_runtime_dir(&runtime_dir(data_dir, xdg.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lp_8_selects_absolute_xdg_or_data_dir_run() {
        let data = Path::new("/var/lib/lattice");
        let absolute = runtime_dir(data, Some(OsStr::new("/run/user/1000")));
        assert_eq!(absolute, Path::new("/run/user/1000/lattice"));
        assert_eq!(
            socket_in_runtime_dir(&absolute),
            Path::new("/run/user/1000/lattice/proc.sock")
        );
        let relative = runtime_dir(data, Some(OsStr::new("relative")));
        assert_eq!(relative, Path::new("/var/lib/lattice/run"));
        let absent = runtime_dir(data, None);
        assert_eq!(absent, Path::new("/var/lib/lattice/run"));
        assert_eq!(
            socket_in_runtime_dir(&absent),
            Path::new("/var/lib/lattice/run/proc.sock")
        );
    }
}
