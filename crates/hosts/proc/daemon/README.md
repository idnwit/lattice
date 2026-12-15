# lattice-proc-daemon

Reusable single-threaded poll-based server core of `latticed-proc`
(`docs/specs/operations/07-latticed-proc.md`). It accepts local Unix-socket
clients, performs the `Hello` handshake, dispatches v1 IPC requests into the
sans-IO `ProcCore`, spawns PTY sessions through `lattice-proc-sys`, fans out
bounded journal subscriptions, and reaps exits until a stop descriptor becomes
readable.

## Quick start

```rust,no_run
use std::os::unix::net::{UnixListener, UnixStream};

use lattice_proc_daemon::{run_server, stop_channel};

# fn example(listener: UnixListener) -> std::io::Result<()> {
let (stop, trigger) = stop_channel()?;
let handle = std::thread::spawn(move || run_server(listener, stop));
drop(trigger);
handle.join().expect("server thread")?;
# Ok(())
# }
```

## Design

- [`run_server`] owns the listener, stop descriptor, clients, journals,
  subscriptions, and live PTY children on one thread; all state is reached
  through `&mut`.
- [`stop_channel`] returns a `StopSignals` wrapper over a readable descriptor
  and the peer stream a caller writes to request a clean stop. The binary uses
  `SIGINT`/`SIGTERM` through `StopSignals::install` instead.
- `Hello`, framing bounds, malformed-frame behavior, journal rules, close and
  wait semantics, and fan-out limits are implemented per LP-15 to LP-46.

## Non-goals

- Log initialization, data-dir/CLI parsing, and process lifetime policy stay
  in the `latticed-proc` binary composition root.
- Process supervision, D60 shared-memory upgrade, and non-Linux adapters are
  out of R9 scope.
