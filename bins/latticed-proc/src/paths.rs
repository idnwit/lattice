use crate::args::ServeArgs;
use crate::error::DaemonError;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// Resolved data directory, runtime directory, and socket path (LP-7, LP-8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Paths {
    pub(crate) data_dir: PathBuf,
    pub(crate) runtime_dir: PathBuf,
    pub(crate) socket: PathBuf,
}

/// Resolves the data dir per PAIR-15, the runtime dir per LP-8, and the
/// default or overridden absolute socket path.
pub(crate) fn resolve(args: &ServeArgs) -> Result<Paths, DaemonError> {
    let data_dir = args
        .data_dir
        .clone()
        .or_else(lattice_pairing::data_dir)
        .ok_or_else(|| {
            DaemonError::usage("no data dir: pass --data-dir or set LATTICE_DATA_DIR")
        })?;
    let runtime_dir = runtime_dir(&data_dir);
    let socket = match &args.socket {
        Some(path) => path.clone(),
        None => runtime_dir.join("proc.sock"),
    };
    Ok(Paths {
        data_dir,
        runtime_dir,
        socket,
    })
}

/// LP-8: `$XDG_RUNTIME_DIR/lattice` when set and absolute, else
/// `<data_dir>/run`.
fn runtime_dir(data_dir: &Path) -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = PathBuf::from(xdg);
        if path.is_absolute() {
            return path.join("lattice");
        }
    }
    data_dir.join("run")
}

/// Creates or validates the runtime directory with mode `0700`, rejecting a
/// symlink (LP-10). Also ensures a custom `--socket` parent directory is a
/// real directory when it differs from the runtime directory.
pub(crate) fn prepare_runtime_dir(paths: &Paths) -> Result<(), DaemonError> {
    prepare_dir(&paths.runtime_dir, true)?;
    let parent = paths
        .socket
        .parent()
        .ok_or_else(|| DaemonError::io("socket path has no parent directory"))?;
    if parent != paths.runtime_dir.as_path() {
        prepare_dir(parent, false)?;
    }
    Ok(())
}

/// Validates a runtime or socket directory and creates it owner-only when absent.
fn prepare_dir(dir: &Path, force_owner_only: bool) -> Result<(), DaemonError> {
    match std::fs::symlink_metadata(dir) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(DaemonError::io(format!(
            "runtime path {} is a symbolic link",
            dir.display()
        ))),
        Ok(metadata) if !metadata.is_dir() => Err(DaemonError::io(format!(
            "runtime path {} is not a directory",
            dir.display()
        ))),
        Ok(_) => {
            if force_owner_only {
                set_owner_only(dir)?;
            }
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(dir).map_err(|error| {
                DaemonError::io(format!("runtime dir {}: {error}", dir.display()))
            })?;
            set_owner_only(dir)
        }
        Err(error) => Err(DaemonError::io(format!(
            "runtime dir {}: {error}",
            dir.display()
        ))),
    }
}

fn set_owner_only(dir: &Path) -> Result<(), DaemonError> {
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|error| DaemonError::io(format!("runtime dir {}: {error}", dir.display())))
}

/// Rejects a symlinked socket or live daemon, replaces a stale socket file,
/// then binds a nonblocking `0600` listener (LP-10 to LP-12).
pub(crate) fn bind_socket_at(path: &Path) -> Result<UnixListener, DaemonError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(DaemonError::io(format!(
                "socket path {} is a symbolic link",
                path.display()
            )));
        }
        Ok(_) => probe_and_replace(path)?,
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => {
            return Err(DaemonError::io(format!(
                "socket path {}: {error}",
                path.display()
            )));
        }
    }
    lattice_proc_sys::bind_socket(path)
        .map_err(|error| DaemonError::socket(format!("bind {}: {error}", path.display())))
}

/// Refuses when a live daemon answers on `path`; otherwise removes the stale
/// file before a fresh bind.
fn probe_and_replace(path: &Path) -> Result<(), DaemonError> {
    match UnixStream::connect(path) {
        Ok(_) => Err(DaemonError::socket(format!(
            "a latticed-proc already listens on {}",
            path.display()
        ))),
        Err(error) if error.kind() == ErrorKind::PermissionDenied => Err(DaemonError::socket(
            format!("cannot probe existing socket {}: {error}", path.display()),
        )),
        Err(_) => std::fs::remove_file(path).map_err(|error| {
            DaemonError::socket(format!("replace stale socket {}: {error}", path.display()))
        }),
    }
}
