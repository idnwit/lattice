# latticed-proc
Status: draft
Owns: the worker process daemon contract: command line, socket, IPC, journals, PTY sessions, logs, and R9 lifecycle behavior.
Abstract: `latticed-proc` is the process daemon of [../core/06-system-model.md](../core/06-system-model.md). It owns process lifetime, PTY masters, and in-memory per-instance journals, and it never networks, parses terminal output, or knows apps. `latticed` connects to it over a local socket; latticed restarts keep processes alive, while latticed-proc renewal is out of R9 scope.
```mermaid
sequenceDiagram
    participant L as latticed
    participant P as latticed-proc
    participant S as child shell
    L->>P: Hello, Open, Spawn, Subscribe, Close, Wait
    P->>S: POSIX session with PTY slave
    S-->>P: PTY output
    P-->>L: Entry records in seq order
    Note over L,P: latticed restarts reconnect and resubscribe
```
## Role and topology
- LP-1: `latticed-proc` owns child processes, PTY masters, and journals; it never opens network sockets, parses VT output, or handles apps, and it runs separately from `latticed`.
- LP-2: R9 is Linux-first; the macOS adapter is deferred until after R9.
- LP-3: The unsafe system-call boundary is isolated in one independent library crate (`lattice-proc-sys`), while `latticed-proc` itself forbids unsafe code and consumes only its safe API.
- LP-4: R9 scope is the daemon, PTY sessions, in-memory journals, and basic IPC only; D60 shared-memory/`execve` in-place upgrade and daemon service supervision are deferred until after R9.
- LP-5: Journals and process tables live in daemon memory, so worker reboot loses them; an unrecoverable daemon loss makes every process-using instance fail per the app SDK instance recovery rule IDR-27.
- LP-6: `latticed` restart never signals `latticed-proc`; processes, journals, process refs, and epochs survive and the new `latticed` reconnects.
## Command line
| Command | Effect |
|---|---|
| `latticed-proc [--data-dir <path>] serve [--socket <path>]` | serves the worker process daemon until a stop signal or fatal failure |
| `latticed-proc --version` | prints `latticed-proc <build version>` per IU-13 and exits zero |
| `latticed-proc --help` | prints usage help and exits zero |
- LP-7: The data dir resolves per PAIR-15 of [../core/07-pairing-config.md](../core/07-pairing-config.md); `--data-dir` takes precedence, defaulting to `$LATTICE_DATA_DIR` then the platform path.
- LP-8: The runtime dir is `$XDG_RUNTIME_DIR/lattice` when that variable is set and absolute, otherwise `<data_dir>/run`; the default socket is `<runtime_dir>/proc.sock`, and `--socket` overrides it with an absolute path.
- LP-9: R9 has no `upgrade` subcommand, no `--resume` flag, and no in-place image replacement.
## Socket and startup
- LP-10: The daemon creates the runtime dir with mode 0700 and refuses a symlinked runtime dir or socket; the socket has mode 0600 and is owned by the daemon user.
- LP-11: On Linux the daemon checks `SO_PEERCRED` and refuses any client whose peer uid differs; the macOS adapter later chooses its equivalent guard.
- LP-12: The daemon refuses to start when a live daemon answers on the socket, replaces a stale socket file, and holds one socket per runtime dir.
- LP-13: Startup runs in order: resolve data dir, open log, prepare runtime dir and bind socket, set the Linux child subreaper, then serve.
- LP-14: Startup failures write `<code>: <message>` plus LF to stderr and exit nonzero, and `SIGINT` or `SIGTERM` flushes the log and exits zero.
| Code | Meaning |
|---|---|
| `proc.usage` | argument grammar or value error |
| `proc.io` | log or runtime path unusable at start |
| `proc.socket` | socket bind failure, live daemon, or peer check failure |
| `proc.sys` | subreaper, PTY, or other fatal system setup failure |
## IPC framing and messages
- LP-15: A frame is `u32 len` big-endian counting payload bytes only, then `u16 type`, `u16 flags`, and TLV payload with `u16 tag`, `u32 len`, bytes; all integers are big-endian.
- LP-16: A frame payload over `MAX_FRAME_LEN` of [../core/03-rpc.md](../core/03-rpc.md) is malformed; `flags` is 0 in v1; listed tags are required exactly once unless marked `*` repeated or `?` optional, repeated non-repeatable tags use the last copy, and unknown tags are ignored.
- LP-17: An unknown message type answers `Error{unsupported}`; a frame that fails to parse answers `Error{malformed}` and then the daemon closes that client.
- LP-18: The first message from a client is `Hello{version: 1, features: 0}`; R9 assigns no feature bits.
- LP-19: Golden v1 fixtures are checked in and never regenerated; v1 changes may only add optional tags or append-only message types and tags without changing existing encodings.
| Request type | Request payload tags | Reply type | Reply payload tags |
|---|---|---|---|
| `0x0001` | `Hello`: `0x01 version=1, 0x02 features=0` | `0x8001` | `Hello`: `0x01 version=1, 0x02 features=0` |
| `0x0002` | `Open`: `0x03 journal, 0x04 meta, 0x05 budget` | `0x8002` | `Opened`: `0x03 journal, 0x0B start_off=0, 0x0C end_off=0, 0x19 start_seq=0, 0x1A next_seq=0` |
| `0x0003` | `Spawn`: `0x03 journal, 0x1B template, 0x06 argv*, 0x07 env*, 0x08 cwd, 0x09 cols, 0x0A rows, 0x0D proc, 0x17 epoch` | `0x8003` | `Spawned`: `0x03 journal, 0x0D proc, 0x17 epoch, 0x0E pid, 0x1B template` |
| `0x0004` | `List`: no tags | `0x8004` | `Journals`: `0x15*` journal records sorted byte-wise by journal |
| `0x0005` | `Subscribe`: `0x03 journal, 0x0B from_off` | `0x8005` | `Entry` replay and live per LP-22, optionally preceded by one `Gap` |
| — | stream gap before `Entry` replay | `0x8006` | `Gap`: `0x03 journal, 0x1E new_start` |
| `0x0006` | `Unsubscribe`: `0x03 journal` | — | no reply |
| `0x0007` | `Trim`: `0x03 journal, 0x1C upto` | `0x8007` | `Trimmed`: `0x03 journal, 0x0B start_off` |
| `0x0008` | `Input`: `0x03 journal, 0x0D proc, 0x17 epoch, 0x0F bytes` | `0x800C` | `InputAck`: `0x03 journal, 0x0D proc, 0x17 epoch` |
| `0x0009` | `Resize`: `0x03 journal, 0x0D proc, 0x17 epoch, 0x09 cols, 0x0A rows` | — | no reply |
| `0x000A` | `Signal`: `0x03 journal, 0x0D proc, 0x17 epoch, 0x10 signo` | — | no reply |
| `0x000B` | `Drop`: `0x03 journal` | `0x8008` | `Dropped`: `0x03 journal` |
| `0x000C` | `Close`: `0x03 journal, 0x1D mode` | `0x800A` | `Closed`: `0x03 journal` |
| `0x000D` | `Wait`: `0x03 journal` | `0x800B` | `Waited`: `0x03 journal` |
| any | any failure | `0x8009` | `Error`: `0x13 code, 0x14 msg` |
| Tag | Encoding | Tag | Encoding |
|---|---|---|---|
| `0x01` | `version u16` | `0x02` | `features u64` |
| `0x03` | `journal`: 16 raw `iid` bytes | `0x04` | `meta` bytes at most `PROC_MAX_META_BYTES` |
| `0x05` | `budget u64` | `0x06` | `argv*` UTF-8 bytes in order |
| `0x07` | `env*` `NAME=VALUE` UTF-8 bytes in order | `0x08` | `cwd` UTF-8 bytes |
| `0x09` | `cols u16` | `0x0A` | `rows u16` |
| `0x0B` | `offset` or `start_off` or `from_off` u64 | `0x0C` | `end_off u64` |
| `0x0D` | `proc u64` | `0x0E` | `pid u32` |
| `0x0F` | `bytes` | `0x10` | `signo i32` |
| `0x11` | `kind u8`: 1 output, 2 exit, 3 resize | `0x12` | `exit?` 5 bytes: kind 0 code or 1 signal, then `i32` |
| `0x13` | `code u16` | `0x14` | `msg` UTF-8 |
| `0x15` | nested journal record | `0x16` | nested process record |
| `0x17` | `epoch u64` | `0x18` | `seq u64` |
| `0x19` | `start_seq u64` | `0x1A` | `next_seq u64` |
| `0x1B` | `template` UTF-8 name bytes | `0x1C` | `upto u64` |
| `0x1D` | `mode u8`: 0 close, 1 kill | `0x1E` | `new_start u64` |
- LP-20: Error codes encode as `1 = unsupported`, `2 = malformed`, `3 = no_such_proc`, `4 = no_such_journal`, `5 = journal_exists`, `6 = busy`, `7 = spawn_failed`, `8 = stale_epoch`, `9 = closing`, with stable daemon `msg` strings `proc.no_such_journal`, `proc.journal_exists`, `proc.closing`, `proc.busy`, `proc.no_such_proc`, `proc.stale_epoch`, `proc.slots`, `proc.exists`, `proc.budget`, `proc.meta`, `proc.template`, `proc.argv`, `proc.size`, `proc.output`, `proc.record`, `proc.corrupt`, and parse failures using `proc.too_long`, `proc.truncated`, `proc.missing_tag`, `proc.bad_value`, `proc.bad_utf8`, `proc.bad_flags`.
- LP-21: A `0x15` journal record has required `0x03 journal, 0x04 meta, 0x0B start_off, 0x0C end_off, 0x19 start_seq, 0x1A next_seq` plus `0x16*` process records sorted ascending proc, and each `0x16` record has required `0x0D proc, 0x0E pid, 0x17 epoch, 0x1B template, 0x09 cols, 0x0A rows` and optional `0x12` exit status.
- LP-22: A `0x8005 Entry` has required `0x03 journal, 0x0B offset, 0x18 seq, 0x0D proc, 0x17 epoch, 0x11 kind` plus kind payload (`0x0F bytes` for output, `0x12 exit` for exit, `0x09 and 0x0A` for resize), while `0x8006 Gap` has `0x03 journal, 0x1E new_start`; `Subscribe` clamps `from_off` to `[0, end_off]`, sends one `Gap{new_start=start_off}` first when clamped `from_off < start_off`, sends retained entries from the first record with start offset at least clamped `from_off` in seq order, then live entries.
## Journal and process rules
- LP-23: One journal exists per instance `iid`; `Open` creates it with opaque `meta` bytes and budget, and a duplicate `iid` answers `journal_exists`.
- LP-24: `Open` accepts budgets from `PROC_MIN_JOURNAL_BUDGET` to `PROC_JOURNAL_BUDGET_MAX` inclusive, and rejects a budget outside that range or oversized meta as `malformed` with `proc.budget` or `proc.meta`.
- LP-25: Every appended record receives the next contiguous `seq` and stored canonical postcard bytes of `{ seq, proc, event }` of PR-52 at start offset equal to current `end_off`; `offset` is the record start byte, `end_off` advances by the stored byte length, empty output is not stored, and offsets and sequences never decrease across `Trim`.
- LP-26: Kept record bytes fit the journal budget; when full, oldest records drop first at record boundaries, `start_off` and `start_seq` move to the oldest kept record start, and an emptied journal has `start_off = end_off` and `start_seq = next_seq`.
- LP-27: A slow subscriber never blocks PTY reads; its buffer pauses at `PROC_MAX_CLIENT_BUF_BYTES`, and a client whose unread replies pass `PROC_MAX_CLIENT_REPLY_BYTES` is disconnected.
- LP-28: `Trim` clamps `upto` to `[0, end_off]`, drops every record whose start offset is below clamped `upto` at record boundaries, moves `start_off` and `start_seq` to the oldest kept boundary or end when empty, and answers `Trimmed{journal, start_off}`.
- LP-29: `Drop` removes a journal only when none of its processes is live, answers `Dropped{journal}` on success, and answers `busy` otherwise.
- LP-30: `Spawn` creates a process in a new POSIX session and process group with the PTY slave as controlling terminal and fds 0 and 1 and 2 on that slave, merging stdout and stderr into one PTY stream, and the program starts with no blocked signals and default signal actions whatever the daemon inherited.
- LP-31: `Spawn` requires an existing non-closing journal, nonempty `argv`, nonzero `cols` and `rows`, a free process slot below `PROC_SLOTS`, a `proc` absent from the table, an `epoch` greater than every journal epoch, and a valid `template`; missing journal or closing journal answer `no_such_journal` or `closing`, full table or daemon failure answers `spawn_failed` with `proc.slots` for the table bound, duplicate proc answers `spawn_failed`, and non-increasing epoch answers `stale_epoch`.
- LP-32: On spawn the daemon starts from its own environment with every `LATTICE_*` variable removed, then applies `Spawn` env entries in order with later duplicates winning.
- LP-33: `latticed` expands a template `$SHELL` argv entry to the worker login shell with fallback `/bin/sh`, and sends spawn env containing `SHELL=<resolved shell>`, `TERM=xterm-256color`, `COLORTERM=truecolor`, and `LATTICE_INSTANCE_ID=<iid>` (the 32-hex ID-25 text) in addition to template env, rejecting template env names reserved by app SDK process rule PR-42.
- LP-34: `Input`, `Resize`, and `Signal` carry `journal`, `proc`, and `epoch`; an epoch mismatch answers `stale_epoch`, an unknown or exited process answers `no_such_proc`, `Resize` changes the PTY size and appends one resize record, success for `Resize` and `Signal` sends no reply, `Input` replies `InputAck` after writing all bytes to the PTY, and out-of-range sizes or signal numbers answer `malformed`.
- LP-35: `latticed` owns the single pending-input queue per process bounded by `PROC_INPUT_QUEUE_MAX_BYTES` of the app SDK process spec and sends at most one `Input` frame per process at a time; the daemon buffers no input beyond that current frame, writes it to the PTY, and then replies `InputAck`.
- LP-36: PTY reads append at most `PROC_OUTPUT_CHUNK_MAX_BYTES` of the app SDK process spec bytes per output record and each record maps one-to-one to a host output `ProcessEvent`; on exit the daemon drains remaining output, appends one exit record, and never auto-respawns.
- LP-37: The daemon reaps exits with a nonblocking wait after every wake and polls at least every 50 ms while any child lives; the Linux subreaper adopts orphaned session descendants and no signal handler is used.
- LP-44: `Close` with mode 0 or 1 marks the journal closing, sends `SIGHUP` for mode 0 or `SIGKILL` for mode 1 even when already closing to each live recorded process group and every `/proc` process whose session id matches a recorded session, repeating after subreaper reaps until no session member lives, and `Spawn` while closing answers `closing`.
- LP-45: `Wait` delays `Waited{journal}` until every recorded process has an exit record and no adopted session descendant remains, replying immediately when none is live.
- LP-46: Close mode 0 is idempotent, kill never downgrades, and the closing mark persists for the journal lifetime so every later `Spawn` answers `closing`; `Drop` answers `busy` while any recorded process is live or any adopted session descendant remains, and answers `Dropped` once none remain.
## Logs and lifecycle
- LP-38: The daemon writes `<data_dir>/logs/latticed-proc.jsonl` per [02-logs.md](02-logs.md) LG rules, logs start, stop, and fatal failures at `INFO` or above, and logs per-frame events at `DEBUG` or below.
- LP-39: Logs never contain process output bytes, input bytes, argv, environment values, or IPC payload bytes.
- LP-40: A client disconnect drops only its subscriptions; processes keep running and a later client may subscribe or list again from any offset.
- LP-41: Closing a client does not affect other clients; one malformed frame closes only that client.
- LP-42: When the daemon stops or dies, PTY masters close and its processes are lost; R9 has no daemon supervision or automatic restart.
- LP-43: Deployments and the compose dev stack start `latticed-proc serve` before `latticed`; R9 adds no user-service supervision for it.
| Constant | Meaning | Value |
|---|---|---|
| `PROC_JOURNAL_BUDGET_MAX` | largest accepted `Open` budget | 256 MiB (268435456) |
| `PROC_MIN_JOURNAL_BUDGET` | smallest accepted `Open` budget | 144 KiB (147456) |
| `PROC_MAX_META_BYTES` | largest `Open` meta byte sequence | 64 KiB (65536) |
| `PROC_SLOTS` | process slots per journal, exited ones included | 64 |
| `PROC_MAX_CLIENT_BUF_BYTES` | per-client fanout buffer pause threshold | code const |
| `PROC_MAX_CLIENT_REPLY_BYTES` | unread reply disconnect threshold | code const |
