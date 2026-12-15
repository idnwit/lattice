# lattice-proc-sys

The isolated operating-system boundary of `latticed-proc` (LP-3). It turns
the PTY, process, signal, subreaper, session-scan, and Unix-socket syscalls
needed by the daemon into a small safe API. It knows nothing about journals,
IPC messages, or Lattice identities.

## Quick start

```rust,no_run
use lattice_proc_sys::{SpawnRequest, spawn};

fn main() -> std::io::Result<()> {
    let request = SpawnRequest::new(
        vec!["/bin/sh".into(), "-c".into(), "printf ready".into()],
        vec!["TERM=xterm-256color".into()],
        Some(".".into()),
        80,
        24,
    );
    let child = spawn(&request)?;
    let (pid, master) = child.into_parts();
    println!("pid={pid} master fd={}", {
        use std::os::fd::AsRawFd as _;
        master.as_raw_fd()
    });
    Ok(())
}
```

## Design

- `spawn` opens `openpt`/`grantpt`/`unlockpt`/`ptsname`, opens the slave
  close-on-exec, sets the initial window size, and spawns through
  `std::process::Command`. The child gets a new session and process group
  (`setsid`), the slave as controlling terminal (`TIOCSCTTY`), and the slave
  on fds 0, 1, and 2. It inherits the daemon environment minus every
  `LATTICE_*` name, then applies the request's `NAME=VALUE` entries in order
  with later duplicates winning (LP-30, LP-32). `cwd` is applied only when
  present and nonempty; `$SHELL` expansion stays in `latticed` (LP-33).
- `resize`, `read_master`, and `write_master` drive the nonblocking master:
  one read or write at a time, with would-block and slave-closed outcomes as
  enum values. Linux slave-closed `EIO` is `PtyRead::Eof`.
- `reap_any_nonblocking` maps `waitpid(-1, WNOHANG)` to one exited or
  signalled child. `signal_process` and `signal_process_group` send a signal
  in `1..=64`. `processes_in_sessions` scans `/proc/<pid>/stat` for the
  session id field, tolerating a `comm` with spaces or parentheses.
- `set_child_subreaper` sets `PR_SET_CHILD_SUBREAPER` on Linux and is a no-op
  elsewhere.
- `StopSignals::install` blocks `SIGINT` and `SIGTERM` and returns a
  nonblocking `signalfd` for polling; call it before creating threads and
  before opening the log. `take_stop` consumes one pending stop. Off Linux it
  returns `Unsupported` because the macOS adapter is deferred (LP-2).
- `bind_socket` binds a nonblocking Unix listener with mode `0600`.
  `peer_allowed` checks `SO_PEERCRED` uid equality on Linux and admits on
  other Unix targets, where the owner-only runtime directory guards.
  `send_nosignal` uses `MSG_NOSIGNAL` on Linux.
- `poll` wraps `poll(2)` with `Duration` timeouts and re-exports `PollFd`
  and `PollFlags`.

## Safety boundary

The crate's only `unsafe` code lives in the private `raw` module, covered by
the single item-scoped `#[allow(unsafe_code)]` on that module in `lib.rs`.
Its unsafe blocks are: `pre_exec` to run `setsid`, `TIOCSCTTY`, and
`sigprocmask` in the forked child; `sigemptyset`, `sigprocmask`, and
`signalfd` for Linux stop signals; `OwnedFd::from_raw_fd` for the
`signalfd`; and `kill(2)` for process and process-group signals. Every block
has a `// SAFETY:` comment. All other wrappers are safe Rust over `rustix`.

## Dependencies

`rustix` with `event`, `fs`, `net`, `process`, `pty`, and `termios` supplies
the PTY, termios, polling, process, credential, and socket syscalls. `libc`
(Unix only, already a workspace dependency) supplies `signalfd`, signal mask
helpers, and `kill(2)` because `rustix` exposes those only through its
unstable hidden runtime module or named signals. `tempfile` is test-only.

## Tests

`tests/pty.rs` spawns `/bin/sh` helpers through the real PTY to check
echo/input, window size and resize, exit status reaping, env sanitization
against `LATTICE_*`, nonblocking I/O, and signals. `tests/socket.rs` checks
socket mode, peer credential admission, send, and poll behavior.
