//! The files of the control socket: the data dir lock, the short address of
//! `NODE_SOCKET`, and an owner-only bind.

use super::ControlError;
use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// Filename of the control socket in the data dir (`NODE_SOCKET`).
pub const NODE_SOCKET: &str = "node.sock";

/// Held by the one process that may write `config.toml` (PAIR-71).
const LOCK_FILE: &str = "node.lock";

/// Private directory a socket is bound in before it gets its name.
const BIND_DIR: &str = ".ns";

/// Longest socket path `sockaddr_un` takes, without its final NUL.
#[cfg(target_os = "linux")]
const MAX_SOCKET_PATH: usize = 107;
#[cfg(not(target_os = "linux"))]
const MAX_SOCKET_PATH: usize = 103;

/// Exclusive use of one data dir, released on drop or process exit.
#[derive(Debug)]
pub struct DataDirLock {
    _file: File,
}

impl DataDirLock {
    /// Takes the lock of `data_dir` without waiting.
    ///
    /// # Errors
    ///
    /// [`ControlError::InUse`] when another process holds it.
    pub fn acquire(data_dir: &Path) -> Result<Self, ControlError> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(data_dir.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(ControlError::InUse),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

/// A data dir as a socket address prefix short enough for `sockaddr_un`.
///
/// Linux reaches a long data dir through `/proc/self/fd/<n>`, which stays
/// valid while this value holds the directory open. Elsewhere a too long path
/// is [`ControlError::PathTooLong`].
#[derive(Debug)]
pub(super) struct SocketDir {
    prefix: PathBuf,
    _open: Option<File>,
}

impl SocketDir {
    pub(super) fn new(data_dir: &Path) -> Result<Self, ControlError> {
        if data_dir.join(NODE_SOCKET).as_os_str().len() <= MAX_SOCKET_PATH {
            return Ok(Self {
                prefix: data_dir.into(),
                _open: None,
            });
        }
        long_dir(data_dir)
    }

    pub(super) fn socket(&self) -> PathBuf {
        self.prefix.join(NODE_SOCKET)
    }

    /// Binds `NODE_SOCKET` so that only its own user can ever open it,
    /// replacing the file a crashed node left (PAIR-69, PAIR-75).
    pub(super) fn bind(&self) -> Result<UnixListener, ControlError> {
        if UnixStream::connect(self.socket()).is_ok() {
            return Err(ControlError::InUse);
        }
        let private = self.prefix.join(BIND_DIR);
        remove_private(&private)?;
        DirBuilder::new().mode(0o700).create(&private)?;
        let temporary = private.join("s");
        let listener = UnixListener::bind(&temporary)?;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
        fs::rename(&temporary, self.socket())?;
        remove_private(&private)?;
        Ok(listener)
    }
}

#[cfg(target_os = "linux")]
fn long_dir(data_dir: &Path) -> Result<SocketDir, ControlError> {
    use std::os::fd::AsRawFd as _;
    let open = File::open(data_dir)?;
    Ok(SocketDir {
        prefix: PathBuf::from(format!("/proc/self/fd/{}", open.as_raw_fd())),
        _open: Some(open),
    })
}

#[cfg(not(target_os = "linux"))]
fn long_dir(_: &Path) -> Result<SocketDir, ControlError> {
    Err(ControlError::PathTooLong)
}

fn remove_private(private: &Path) -> std::io::Result<()> {
    match fs::remove_dir_all(private) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}
