//! The crate's only `unsafe` code: the PTY `pre_exec` hook, and taking over the fds an
//! earlier image passed through `execve` (14-proc-state.md, rules 15–16).

use std::io;
use std::os::fd::{BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::Command;

/// Makes `slave` the controlling tty of `cmd`'s child, in a new session.
pub(crate) fn set_ctty(cmd: &mut Command, slave: OwnedFd) {
    // SAFETY: the closure runs in the forked child before exec. It only calls
    // setsid(2) and ioctl(TIOCSCTTY), both async-signal-safe raw syscalls that
    // neither allocate nor take locks. `slave` stays open until exec (CLOEXEC).
    unsafe {
        cmd.pre_exec(move || {
            rustix::process::setsid()?;
            rustix::process::ioctl_tiocsctty(&slave)?;
            Ok(())
        });
    }
}

/// A `FD_CLOEXEC` duplicate of inherited fd `raw`, leaving `raw` itself untouched.
/// `EBADF` when `raw` is not open; `InvalidInput` for stdio or a negative number.
pub(crate) fn dup_inherited(raw: RawFd) -> io::Result<OwnedFd> {
    if raw <= 2 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // SAFETY: `raw` comes from our own `--resume` arguments or a region's process table,
    // written by the image that `execve`d us with these fds open and without
    // `FD_CLOEXEC`. Nothing in this image closes them while the borrow lives: it ends with
    // this call.
    let fd = unsafe { BorrowedFd::borrow_raw(raw) };
    Ok(rustix::io::fcntl_dupfd_cloexec(fd, 3)?)
}

/// Takes ownership of inherited fd `raw`, so dropping it closes it. Errors as
/// [`dup_inherited`].
pub(crate) fn adopt_inherited(raw: RawFd) -> io::Result<OwnedFd> {
    drop(dup_inherited(raw)?);
    // SAFETY: as in `dup_inherited`, and `raw` is open (the dup above succeeded). The
    // caller adopts each number once and no other owner of `raw` exists in this image:
    // `resume` checks that the argument fds are distinct and that every PTY master differs
    // from them, from the fds it opened, and from every other master.
    Ok(unsafe { OwnedFd::from_raw_fd(raw) })
}
