# latticed-proc

The worker process daemon of `docs/specs/operations/07-latticed-proc.md`
(LP-1 to LP-46). It owns child processes, PTY masters, and in-memory
per-instance journals, and serves `latticed` over a local Unix socket. It is
a thin single-threaded `poll` composition root: `lattice-proc-state` owns the
sans-IO journal and process-table core, `lattice-proc-wire` and
`lattice-proc-ipc` own the v1 framing and messages, `lattice-proc-sys` is the
safe OS boundary, and `lattice-proc-daemon` owns the reusable server loop and
client dispatch. It
never opens a network socket, parses terminal output, or knows apps.

```text
latticed-proc [--data-dir <path>] serve [--socket <path>]
latticed-proc --version
latticed-proc --help
```

## Behavior

- `--version` prints `latticed-proc <build version>` and exits zero (IU-13); `--help` prints usage help and exits zero.
  R9 has no `upgrade` subcommand and no `--resume` flag (LP-9).
- The data dir resolves per PAIR-15; `--data-dir` takes precedence, defaulting to `$LATTICE_DATA_DIR`, then the platform path (LP-7).
  The runtime dir is `$XDG_RUNTIME_DIR/lattice` when that variable is
  absolute, else `<data_dir>/run` (LP-8). The default socket is
  `<runtime_dir>/proc.sock`; `--socket` overrides it with an absolute path.
- Startup runs in order: resolve the data dir, open the log, prepare the
  runtime dir and bind, set the Linux child subreaper, then serve (LP-13).
  The runtime dir is mode `0700` and symlinked runtime paths or sockets are
  refused; the socket is mode `0600` (LP-10). A live daemon on the socket is
  refused (`proc.socket`); a stale socket file is replaced (LP-12). Linux
  `SO_PEERCRED` refuses clients of another uid (LP-11).
- Failures write `<code>: <message>` plus LF to stderr and exit nonzero:
  `proc.usage`, `proc.io`, `proc.socket`, or `proc.sys` (LP-14). `SIGINT` and
  `SIGTERM` flush the log and exit zero. Nothing reaches stdout while
  serving.
- The daemon logs JSON lines to `<data_dir>/logs/latticed-proc.jsonl` per
  `docs/specs/operations/02-logs.md` (LP-38). It logs start, stop, and fatal
  failures at `INFO` or above, per-frame events at `DEBUG` or below, and
  never logs output bytes, input bytes, argv, env values, or IPC payload
  bytes (LP-39).
- R9 has no D60 shared-memory/`execve` upgrade and no daemon supervision
  (LP-4). Stopping the daemon closes PTY masters and loses its processes
  (LP-42).

## IPC and journals

The first client frame must be `Hello{version: 1, features: 0}` (LP-18).
Frames follow LP-15 to LP-22 in `lattice-proc-wire` and `lattice-proc-ipc`.
Unknown message types answer `Error{unsupported}`; a frame that fails to
parse answers `Error{malformed}` and closes only that client (LP-17, LP-41).

`Open`, `Spawn`, `List`, `Subscribe`, `Unsubscribe`, `Trim`, `Input`,
`Resize`, `Signal`, `Drop`, `Close`, and `Wait` dispatch against
`ProcCore` and the live child table. Journals store canonical postcard
records in sequence order with budget eviction (LP-23 to LP-29). PTY reads
append at most `PROC_OUTPUT_CHUNK_MAX_BYTES` per output record (LP-36).
`Input` writes the current frame only and answers `InputAck` once all bytes
are written (LP-35). `Resize` changes the PTY size and journals one resize
record (LP-34). On exit the daemon drains remaining output, appends one exit
record, and never auto-respawns (LP-36).

A subscriber's cursor is independent of other clients: a slow subscriber
pauses at `PROC_MAX_CLIENT_BUF_BYTES` without blocking PTY reads, receives a
`Gap` when its cursor falls behind retained history, and a client whose
unread replies pass `PROC_MAX_CLIENT_REPLY_BYTES` is disconnected (LP-22,
LP-27). Disconnecting a client drops only its subscriptions; processes keep
running (LP-40).

Children start in a new POSIX session and process group with the PTY slave
as controlling terminal and fds 0, 1, and 2 merged into one stream (LP-30).
The child env is the daemon's env without `LATTICE_*`, then the `Spawn` env
entries in order with later duplicates winning (LP-32). `latticed` expands
`$SHELL` and resolves template env before sending `Spawn` (LP-33); this
daemon executes argv as given. An empty `cwd` inherits the daemon cwd.

`Close` marks the journal closing for its lifetime and signals each live
recorded process group plus every `/proc` process whose session id matches a
recorded session, using `SIGHUP` for mode 0 or `SIGKILL` for mode 1 and
repeating after reaps until no session member lives (LP-44, LP-46). `Wait`
delays until every recorded process has an exit record and no adopted
session descendant remains (LP-45). `Drop` answers `busy` while any recorded
process is live or adopted descendant remains (LP-46).

## Design

| Module | Responsibility |
|---|---|
| `main` | binary entry, `--version`, and stderr failure lines |
| `args` | clap grammar `serve`, `--data-dir`, `--socket`, `--version` |
| `error` | stable `proc.*` fatal classes and wire error mapping |
| `paths` | data/runtime/socket resolution, dir permissions, stale-socket probe, bind |
| `start` | startup order, log init, subreaper, serve, shutdown log flush |
| `server` | single-owner poll loop, client accept, reap/maintain hook, output service |
| `clients` | client frame decoding, `Hello` handshake, reply queue, flush, disconnect |
| `dispatch` | request dispatch to state and live child operations |
| `live` | PTY spawn, nonblocking master I/O, input completion, resize, signals, exit drain |
| `descendants` | Linux subreaper session reconciliation and closing re-signal |
| `fanout` | subscriber replay/live cursors, `Gap`, wait completion |
| `limits` | code constants for buffers, poll interval, drain and read rounds |

The loop is single-threaded with one owner for every piece of mutable
state; there are no locks, atomics, or channels. `poll` waits on the stop
`signalfd`, the listener, client sockets, and PTY masters, with a 50 ms
timeout while any child lives (LP-37). `SIGINT` and `SIGTERM` are blocked
before `lattice-log` starts its writer thread and consumed through the
`signalfd`, so no signal handler is installed.

## Errors

Fatal startup and runtime failures use the classes of LP-14: `proc.usage`
for argument grammar or values, `proc.io` for log or runtime paths, and
`proc.socket` for bind failures, live daemons, or peer checks. `proc.sys`
covers subreaper, signal, and other fatal system setup failures. Request
failures answer `Error{code, msg}` with LP-20 codes and stable `proc.*` text
via `StateError`, the wire parse errors of `lattice-proc-wire`, and
`proc.spawn` for an OS spawn failure beyond the table bound.

## Tests

`tests/daemon.rs` drives the real binary over a temp Unix socket: CLI and
startup failures, socket permissions, malformed clients, handshake,
Open/Spawn/List/Subscribe/Trim/Unsubscribe, PTY output chunking and exit
status, Input/InputAck, Resize and `stty size`, Signal, Close modes with
Wait and idempotence, Drop with live and adopted session descendants, env
sanitization, logs redaction/rotation/restart, graceful SIGTERM/SIGINT, and
multi-client fan-out with slow-subscriber `Gap` behavior. The helper
harness in `tests/common/mod.rs` bounds every wait and reaps the daemon on
drop.
