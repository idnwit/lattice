# latticed-proc

The frozen process daemon: PTYs, children, per-instance journals, and the IPC server for `latticed`.

## Responsibilities

- Spawn children on PTYs, own the masters, resize them, and reap exits.
- Keep one journal per app instance: the output and exits of its processes, in read order.
- Serve `latticed` over a unix socket with the `lattice-proc-ipc` v1 protocol
  (`docs/architecture/04-worker.md` › Local IPC).

Not responsible for (this directory's `AGENTS.md` has the frozen-daemon rules):

- Upgrades. It never restarts for one; `latticed` restarts and rebuilds from its journals.
- Apps. `Open` takes opaque meta; `Spawn` takes opaque argv, env and cwd and names a journal.
- Async runtimes, networking and VT parsing.

## Design

Owner spec: `docs/architecture/04-worker.md`. Sync, single-threaded, `poll`-based.

- `server`: the `poll` loop over the listener, clients, PTY masters and child exits. Exits
  are found by `wait(WNOHANG)` after every wake; while a child lives the loop wakes at least
  every 50 ms. No signal handler.
- `requests`: dispatch of the Local IPC table. An unknown message type answers `Unsupported`;
  a malformed frame answers `Malformed` and closes the client.
- `journal`: sans-IO core addressed by absolute byte offsets (`docs/architecture/04-worker.md`
  › Journal), checked by a proptest state machine.
- `fanout`: subscriber cursors per journal. A slow subscriber never blocks the PTY reader.
- `pty`: PTY spawn and control, the only `unsafe` site (`pre_exec`). A child gets a new
  session with the slave as controlling tty. Its env is the daemon's env without `LATTICE_*`
  vars, with the spawn spec's vars on top (`docs/architecture/04-worker.md` › Child env).

On Linux it makes itself the child subreaper (`PR_SET_CHILD_SUBREAPER`).

## Usage

It takes no arguments. Start it before `latticed`:

```text
latticed-proc
```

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

## Invariants

- Journal: `start_off ≤ end_off`; kept bytes stay within the budget after every push; offsets
  only grow, also across `trim`; a read below `start_off` returns `Gap` exactly when entries
  were dropped or trimmed.
- Peers of another uid are refused on Linux (`SO_PEERCRED`). On macOS the 0700 dir guards.
- A client whose output buffer passes 4 MiB is disconnected. Pending PTY input above 1 MiB
  per process is dropped.
