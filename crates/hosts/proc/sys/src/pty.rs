use std::ffi::OsStr;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::process::{Command, Stdio};

use rustix::fs::{Mode, OFlags};
use rustix::io::{Errno, FdFlags};
use rustix::pty::OpenptFlags;
use rustix::termios::Winsize;

/// Prefix of the daemon's own settings; no child inherits it (LP-32).
const DAEMON_VAR_PREFIX: &[u8] = b"LATTICE_";

/// Parameters of one PTY child spawn (LP-30, LP-32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnRequest {
    argv: Vec<String>,
    env: Vec<String>,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
}

impl SpawnRequest {
    /// Builds a spawn request. `env` entries are `NAME=VALUE` strings in
    /// order; duplicate names later in the list win (LP-32).
    pub fn new(
        argv: Vec<String>,
        env: Vec<String>,
        cwd: Option<String>,
        cols: u16,
        rows: u16,
    ) -> Self {
        Self {
            argv,
            env,
            cwd,
            cols,
            rows,
        }
    }
}

/// A spawned child and the nonblocking PTY master that owns its terminal.
#[derive(Debug)]
pub struct Child {
    pid: u32,
    master: OwnedFd,
}

impl Child {
    /// The child's OS pid.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// The PTY master.
    pub fn master(&self) -> &OwnedFd {
        &self.master
    }

    /// Splits the child into its pid and PTY master.
    pub fn into_parts(self) -> (u32, OwnedFd) {
        (self.pid, self.master)
    }
}

/// One nonblocking PTY master read outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtyRead {
    /// Bytes were copied into the caller's buffer.
    Data(usize),
    /// No bytes are ready now.
    WouldBlock,
    /// All slave descriptors are closed (Linux reports `EIO`).
    Eof,
}

/// One nonblocking PTY master write outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtyWrite {
    /// Bytes were accepted.
    Wrote(usize),
    /// The kernel buffer is full now.
    WouldBlock,
    /// The slave side is gone or the master is unusable.
    Closed,
}

/// Opens a PTY pair and spawns `request` with the slave as controlling tty
/// and fds 0, 1, and 2 (LP-30, LP-32).
///
/// The child starts in a new POSIX session and process group. Its env starts
/// from this process's environment with every `LATTICE_*` name removed, then
/// applies `request.env` in order. An empty `cwd` inherits this process's cwd.
///
/// # Errors
///
/// Any PTY, process, or descriptor failure from the operating system, or
/// [`io::ErrorKind::InvalidInput`] when `argv` is empty or an env entry is not
/// `NAME=VALUE`.
pub fn spawn(request: &SpawnRequest) -> io::Result<Child> {
    let (program, args) = request
        .argv
        .split_first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "argv is empty"))?;
    let (master, slave) = open_pair()?;
    resize(&master, request.cols, request.rows)?;
    rustix::io::ioctl_fionbio(&master, true)?;

    let mut cmd = Command::new(OsStr::from_bytes(program.as_bytes()));
    sanitize_inherited_env(&mut cmd);
    cmd.args(args.iter().map(|arg| OsStr::from_bytes(arg.as_bytes())));
    apply_spawn_env(&mut cmd, &request.env)?;
    cmd.stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave.try_clone()?));
    if let Some(cwd) = &request.cwd
        && !cwd.is_empty()
    {
        cmd.current_dir(OsStr::from_bytes(cwd.as_bytes()));
    }
    crate::raw::set_ctty(&mut cmd, slave);
    let child = cmd.spawn()?;
    Ok(Child {
        pid: child.id(),
        master,
    })
}

/// Removes every `LATTICE_*` variable inherited from the daemon env (LP-32).
fn sanitize_inherited_env(cmd: &mut Command) {
    let names: Vec<_> = std::env::vars_os().map(|(name, _)| name).collect();
    for name in names {
        if name.as_bytes().starts_with(DAEMON_VAR_PREFIX) {
            cmd.env_remove(name);
        }
    }
}

/// Applies `NAME=VALUE` entries in order; later duplicate names win (LP-32).
fn apply_spawn_env(cmd: &mut Command, env: &[String]) -> io::Result<()> {
    for entry in env {
        let Some((name, value)) = entry.split_once('=') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "env entry needs NAME=VALUE",
            ));
        };
        if name.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "env name is empty",
            ));
        }
        cmd.env(
            OsStr::from_bytes(name.as_bytes()),
            OsStr::from_bytes(value.as_bytes()),
        );
    }
    Ok(())
}

/// Opens a PTY master/slave pair, both close-on-exec, with the slave opened
/// without taking a controlling terminal.
fn open_pair() -> io::Result<(OwnedFd, OwnedFd)> {
    let master = rustix::pty::openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    rustix::io::fcntl_setfd(&master, FdFlags::CLOEXEC)?;
    rustix::pty::grantpt(&master)?;
    rustix::pty::unlockpt(&master)?;
    let name = rustix::pty::ptsname(&master, Vec::new())?;
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
    let slave = rustix::fs::open(name.as_c_str(), flags, Mode::empty())?;
    Ok((master, slave))
}

/// Sets the PTY window size through the master.
///
/// # Errors
///
/// Any terminal ioctl failure.
pub fn resize(master: &OwnedFd, cols: u16, rows: u16) -> io::Result<()> {
    let size = Winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    Ok(rustix::termios::tcsetwinsize(master, size)?)
}

/// Reads once from a nonblocking PTY master.
///
/// # Errors
///
/// Unexpected OS read errors other than would-block, interrupt, and Linux
/// slave-closed `EIO`.
pub fn read_master(master: &OwnedFd, buf: &mut [u8]) -> io::Result<PtyRead> {
    match rustix::io::read(master, buf) {
        Ok(0) => Ok(PtyRead::Eof),
        Ok(n) => Ok(PtyRead::Data(n)),
        Err(Errno::AGAIN | Errno::INTR) => Ok(PtyRead::WouldBlock),
        Err(Errno::IO) => Ok(PtyRead::Eof),
        Err(error) => Err(error.into()),
    }
}

/// Writes once to a nonblocking PTY master.
///
/// # Errors
///
/// Never returns an OS error; would-block, interrupt, and closed-slave
/// failures map to [`PtyWrite::WouldBlock`] or [`PtyWrite::Closed`].
pub fn write_master(master: &OwnedFd, bytes: &[u8]) -> io::Result<PtyWrite> {
    match rustix::io::write(master, bytes) {
        Ok(n) => Ok(PtyWrite::Wrote(n)),
        Err(Errno::AGAIN | Errno::INTR) => Ok(PtyWrite::WouldBlock),
        Err(_) => Ok(PtyWrite::Closed),
    }
}
