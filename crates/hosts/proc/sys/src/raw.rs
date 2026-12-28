// The crate's only unsafe code lives here. Each unsafe block states its
// safety argument; the lib.rs module attribute is the single allow item.

use std::io;
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::process::Command;

/// Registers the `pre_exec` hook that puts the child into a new session and
/// makes `slave` its controlling terminal before exec.
pub(crate) fn set_ctty(cmd: &mut Command, slave: OwnedFd) {
    // SAFETY: `pre_exec` runs this closure in the forked child before exec.
    // It only calls async-signal-safe functions: setsid(2), ioctl(TIOCSCTTY),
    // signal(2) to drop inherited ignored signals, and sigprocmask(2) to
    // restore an empty signal mask because the daemon blocks its stop
    // signals. It allocates nothing and takes no locks.
    // `slave` stays open until exec (FD_CLOEXEC), after the hook uses it.
    unsafe {
        cmd.pre_exec(move || {
            rustix::process::setsid()?;
            rustix::process::ioctl_tiocsctty(&slave)?;
            reset_ignored_signals()?;
            reset_signal_mask()?;
            Ok(())
        });
    }
}

/// Restores the default action of the signals a parent commonly ignores
/// (LP-30). A script that starts the daemon in the background ignores
/// `SIGINT` and `SIGQUIT`, and exec would pass that on to every program.
fn reset_ignored_signals() -> io::Result<()> {
    const SIGNALS: [libc::c_int; 9] = [
        libc::SIGHUP,
        libc::SIGINT,
        libc::SIGQUIT,
        libc::SIGTERM,
        libc::SIGPIPE,
        libc::SIGCHLD,
        libc::SIGTSTP,
        libc::SIGTTIN,
        libc::SIGTTOU,
    ];
    for signo in SIGNALS {
        // SAFETY: signal(2) with SIG_DFL installs no handler, is
        // async-signal-safe, and changes only this forked child.
        if unsafe { libc::signal(signo, libc::SIG_DFL) } == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Clears the child's inherited signal mask after fork, before exec.
fn reset_signal_mask() -> io::Result<()> {
    // SAFETY: sigemptyset initializes a child-local sigset_t with no signal
    // bits, and sigprocmask writes only the calling thread's signal mask.
    // Both are async-signal-safe.
    unsafe {
        let mut empty: libc::sigset_t = std::mem::zeroed();
        if libc::sigemptyset(&mut empty) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Blocks `SIGINT` and `SIGTERM` and returns a nonblocking `signalfd` for them.
#[cfg(target_os = "linux")]
pub(crate) fn stop_signal_fd() -> io::Result<OwnedFd> {
    // SAFETY: sigemptyset/sigaddset initialize a local sigset_t containing
    // only SIGINT and SIGTERM. sigprocmask blocks only those signals in this
    // single-threaded process before any worker thread is created. signalfd
    // returns either a new owned fd or -1; on success the fd ownership moves
    // into `OwnedFd` immediately.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        if libc::sigemptyset(&mut set) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigaddset(&mut set, libc::SIGINT) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigaddset(&mut set, libc::SIGTERM) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = libc::signalfd(-1, &set, libc::SFD_NONBLOCK | libc::SFD_CLOEXEC);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

/// Off Linux, blocks `SIGINT` and `SIGTERM` and serves them through a
/// nonblocking pipe fed by one `sigwait` thread, matching the signalfd shape.
#[cfg(not(target_os = "linux"))]
pub(crate) fn stop_signal_fd() -> io::Result<OwnedFd> {
    // SAFETY: sigemptyset/sigaddset initialize a local sigset_t containing
    // only SIGINT and SIGTERM. sigprocmask blocks those signals process-wide
    // when called before any other thread exists, so they never run a
    // handler and sigwait can consume them synchronously. pipe(2) returns
    // two owned fds or -1. fcntl(F_SETFD/F_SETFL) only toggles flags on fds
    // this process owns. The sigwait thread writes at most one byte per
    // consumed signal and never closes its write end.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        if libc::sigemptyset(&mut set) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigaddset(&mut set, libc::SIGINT) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigaddset(&mut set, libc::SIGTERM) != 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::sigprocmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut pair = [0_i32; 2];
        if libc::pipe(pair.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let (read, write) = (pair[0], pair[1]);
        for fd in [read, write] {
            if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) != 0
                || libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) != 0
            {
                let error = io::Error::last_os_error();
                libc::close(read);
                libc::close(write);
                return Err(error);
            }
        }
        std::thread::spawn(move || {
            loop {
                let mut signo = 0_i32;
                if libc::sigwait(&set, &mut signo) == 0 {
                    let byte = [1_u8; 1];
                    // EAGAIN means the pipe is full, and one pending byte already
                    // reports the stop; the write end stays open either way.
                    let _written = libc::write(write, byte.as_ptr().cast(), 1);
                }
            }
        });
        Ok(OwnedFd::from_raw_fd(read))
    }
}

/// Sends `signo` to `pid`, which the caller validates as nonzero.
pub(crate) fn kill_pid(pid: u32, signo: i32) -> io::Result<()> {
    let raw = libc::pid_t::try_from(pid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pid out of range"))?;
    if raw <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pid must be positive",
        ));
    }
    // SAFETY: kill(2) takes a positive pid and a signal number that the safe
    // API already restricted to 1..=64.
    let result = unsafe { libc::kill(raw, signo) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Sends `signo` to every process in group `pgid`, which the caller validates
/// as nonzero.
pub(crate) fn kill_pgroup(pgid: u32, signo: i32) -> io::Result<()> {
    let raw = libc::pid_t::try_from(pgid)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "pgid out of range"))?;
    if raw <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pgid must be positive",
        ));
    }
    let target = raw
        .checked_neg()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "pgid out of range"))?;
    // SAFETY: kill(2) with a negative pid signals the process group whose id
    // is its negation, and `signo` is restricted by the safe API to 1..=64.
    let result = unsafe { libc::kill(target, signo) };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
