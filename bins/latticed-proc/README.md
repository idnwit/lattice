# latticed-proc

The frozen process daemon: PTYs, children, per-instance journals, and the IPC server for `latticed`. It upgrades in place (D60).

## Responsibilities

- Spawn children on PTYs, own the masters, resize them, and reap exits.
- Keep one journal per app instance: the output and exits of its processes, in read order.
  Each journal and its process table live in one `lattice-proc-state` region.
- Serve `latticed` over a unix socket with the `lattice-proc-ipc` v1 protocol
  (`docs/architecture/04-worker.md` › Local IPC).

Not responsible for (this directory's `AGENTS.md` has the frozen-daemon rules):

- Restarts. An upgrade replaces its image in place (`execve`): same pid, children and PTYs
  (`docs/architecture/14-proc-state.md`). `latticed` restarts and rebuilds from the journals.
- Apps. `Open` takes opaque meta; `Spawn` takes opaque argv, env and cwd and names a journal.
- Async runtimes, networking and VT parsing.

## Design

Owner spec: `docs/architecture/04-worker.md`. Sync, single-threaded, `poll`-based.

- `server`: the `poll` loop over the listener, clients, PTY masters and child exits. Exits
  are found by `wait(WNOHANG)` after every wake; while a child lives the loop wakes at least
  every 50 ms. No signal handler.
- `requests`: dispatch of the Local IPC table. An unknown message type answers `Unsupported`;
  a malformed frame answers `Malformed` and closes the client.
- `procs`: PTY reads into the journals, pending input, and reaping.
- `fanout`: subscriber cursors per journal. A slow subscriber never blocks the PTY reader.
- `pty`: PTY spawn and control. A child gets a new session with the slave as controlling
  tty. Its env is the daemon's env without `LATTICE_*` vars, with the spawn spec's vars on
  top (`docs/architecture/04-worker.md` › Child env).
- `upgrade`: `Upgrade{path}` (`--check-layout`, close clients, clear `FD_CLOEXEC`, `execve`)
  and `--resume` in the new image, with the `latticed-proc.prev` fallback.
- `client`: the `upgrade` command.
- `sys`: the only `unsafe` item: the PTY `pre_exec` hook, and taking over inherited fds.

On Linux it makes itself the child subreaper (`PR_SET_CHILD_SUBREAPER`).

## Usage

With no arguments it serves. Start it before `latticed`:

```text
latticed-proc                      # serve
latticed-proc --version            # print `latticed-proc <version>` (its own version)
latticed-proc --check-layout 1     # exit 0 when this binary reads region layout 1
latticed-proc upgrade [--force]    # make the running daemon this binary, in place
```

The version is the daemon's own, not the workspace version: every change to this crate or
to `crates/hosts/proc/` (`lattice-proc-wire`, `lattice-proc-ipc`, `lattice-proc-state`) raises
it, and an equal version is never upgraded (`docs/architecture/14-proc-state.md` rules 20–22).

`upgrade` exits 0 when the daemon now runs this version (or already did; `--force` upgrades
anyway), 1 when the upgrade failed and the old daemon still serves, 2 when the running daemon
cannot upgrade in place, and 3 when no daemon answers. `--resume` is internal: the old image
passes it to the new one.

| Env var | Effect |
|---|---|
| `LATTICE_PROC_SOCK` | Socket path; overrides the default |
| `XDG_RUNTIME_DIR`, `TMPDIR` | Default socket: `proc.sock` in `$XDG_RUNTIME_DIR/lattice`, else `$TMPDIR/lattice-<uid>`, else `/tmp/lattice-<uid>` |

The path comes from `lattice_proc_ipc::default_socket_path`. The socket's parent dir is created
and set to mode 0700.

## Errors

It prints the cause to stderr and exits 1 when:

- `PR_SET_CHILD_SUBREAPER` fails (Linux).
- The socket cannot be bound. A live daemon on the path gives `AddrInUse`; a stale socket file is replaced.
- `poll` fails.
- `--resume` fails its checks and `latticed-proc.prev` cannot run in its place.

## Invariants

- Journal: the invariants of `lattice-proc-state` (offsets only grow; `Gap` exactly when
  entries were dropped or trimmed; a journal's region, and so what it keeps, fits its budget).
- Upgrade: the pid, the children, every journal range and every PTY master survive it
  (`tests/upgrade.rs`). A failed check leaves the old image serving.
- Peers of another uid are refused on Linux (`SO_PEERCRED`). On macOS the 0700 dir guards.
- A client whose output buffer passes 4 MiB is disconnected. Pending PTY input above 1 MiB
  per process is dropped.
