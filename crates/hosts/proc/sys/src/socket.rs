use std::io;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;

/// Binds a nonblocking Unix listener at `path` with mode `0600` (LP-10).
///
/// The caller prepares the directory and rejects symlinked or live paths
/// before calling this.
///
/// # Errors
///
/// Any bind, chmod, or nonblocking setup failure.
pub fn bind_socket(path: &Path) -> io::Result<UnixListener> {
    let listener = UnixListener::bind(path)?;
    rustix::fs::chmod(path, rustix::fs::Mode::from_bits_truncate(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

/// Whether `sock` belongs to this process's uid (LP-11).
///
/// On Linux this checks `SO_PEERCRED`. Off Linux it returns `true`; the
/// macOS adapter is deferred (LP-2) and the owner-only runtime directory is
/// the guard.
pub fn peer_allowed(sock: &UnixStream) -> bool {
    #[cfg(target_os = "linux")]
    {
        rustix::net::sockopt::socket_peercred(sock)
            .is_ok_and(|credentials| credentials.uid == rustix::process::getuid())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _unused = sock;
        true
    }
}

/// Sends bytes on a Unix socket without raising `SIGPIPE` on Linux.
///
/// # Errors
///
/// Any send failure, with would-block reported as
/// [`io::ErrorKind::WouldBlock`].
pub fn send_nosignal(sock: &UnixStream, bytes: &[u8]) -> io::Result<usize> {
    #[cfg(target_os = "linux")]
    let flags = rustix::net::SendFlags::NOSIGNAL;
    #[cfg(not(target_os = "linux"))]
    let flags = rustix::net::SendFlags::empty();
    Ok(rustix::net::send(sock, bytes, flags)?)
}
