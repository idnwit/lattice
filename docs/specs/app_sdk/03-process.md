# Process
Status: draft
Owns: the app-facing process contract: types, spawn templates, host operations, lifecycle, recovery journal, and instance termination.
Abstract: a runner drives processes only through declared manifest templates and separate host calls. Process output reaches viewers only as committed app state in the typed-delta tree of [../core/04-sync-protocol.md](../core/04-sync-protocol.md). Port substitution rules live in [06-ports.md](06-ports.md). R9 grants process use only to built-in trusted `lattice:app@1.1.0` runners declaring a spawn template.
```mermaid
flowchart LR
    viewer["viewer"] -- "intent (rpc)" --> runner["runner"] -- "separate host calls" --> host["worker process host"] --> proc["latticed-proc"]
    proc -- "process events" --> runner -- "committed state" --> state["typed-delta state tree"] --> viewer
```
- PR-1. A process belongs to exactly one app instance.
- PR-2. A runner spawns only commands declared in manifest `[[spawn]]` templates.
- PR-3. Template arguments are fixed except PR-8 `$SHELL` and port holes only once ports lands, because v1.1.0 rejects `[ports]` per manifest MF-26.
- PR-4. Process output returns into app state, never directly to viewers.
- PR-5. `latticed` restart does not kill worker processes.
- PR-6. Closing an instance stops its processes and then removes the instance.
- PR-7. Force kill is explicit user intent; the platform never escalates automatically.
## Types and encodings
- PR-40. The records and enums of the table encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md), with normative field and variant indices, append-only evolution, and these bounds.
| Type | Encoding | Bounds |
|---|---|---|
| `ProcRef` | record `{ proc: u64, epoch: u64 }` | both nonzero |
| `ExitStatus` | variant `0 = code(i32)`, `1 = signal(i32)` | — |
| `Signal` | enum `0 = hup`, `1 = int`, `2 = term`, `3 = kill`, `4 = quit`, `5 = usr1`, `6 = usr2`, `7 = cont`, `8 = stop` | — |
| `Size` | record `{ cols: u16, rows: u16 }` | `1..=MAX_PTY_COLS`, `1..=MAX_PTY_ROWS` |
| `SpawnTemplate` | record `{ name: string, argv: list<string>, env: list<string> }` | table bounds of PR-41 |
| `ProcessEvent` | enum `0 = output { proc: ProcRef, bytes: bytes }`, `1 = exit { proc: ProcRef, status: ExitStatus }`, `2 = resize { proc: ProcRef, size: Size }`, `3 = gap` | encoded at most `MAX_PROCESS_EVENT_BYTES`; output bytes at most `PROC_OUTPUT_CHUNK_MAX_BYTES` |
| `ProcessError` | enum `0 = no_grant`, `1 = unknown_template`, `2 = invalid_template`, `3 = unknown_proc`, `4 = stale_epoch`, `5 = size_out_of_range`, `6 = write_too_large`, `7 = input_full`, `8 = spawn_failed`, `9 = limit_reached`, `10 = closing`, `11 = process_gone` | — |
## Manifest spawn templates
- PR-8. Template `argv` is fixed by the manifest except exact `$SHELL` entries, replaced by the worker login shell with fallback `/bin/sh`.
- PR-9. Runner input never concatenates unrestricted strings into `argv`.
- PR-10. The default working directory of a project-bound instance is the bound project root per [04-fs.md](04-fs.md); for a worker-mode instance it is a platform-owned per-instance scratch directory.
- PR-11. A runner chooses only among declared templates at runtime.
- PR-41. `SpawnTemplate` encodes `name`, `argv`, `env` in that order, with `name` matching `[a-z][a-z0-9_]*` and at most `MAX_SPAWN_NAME_BYTES`, `argv` in authored order with `1..=MAX_SPAWN_ARGS` entries of at most `MAX_SPAWN_ARG_BYTES`, and `env` entries `NAME=VALUE` with nonempty `[A-Za-z_][A-Za-z0-9_]*` names, unique names, and byte-wise ascending name order, at most `MAX_SPAWN_ENV_VARS` entries of at most `MAX_SPAWN_ENV_BYTES`.
- PR-42. Template env never names `SHELL`, `TERM`, `COLORTERM`, or any `LATTICE_*` name, and v1 create params are empty so `init` receives zero bytes with no cwd override of PR-10.
- PR-43. The only v1 template holes are PR-8 `$SHELL` and the reserved `{port.<name>}` form per [06-ports.md](06-ports.md), which no v1.1.0 manifest may enable because MF-26 rejects `[ports]`, while typed parameter holes are deferred.
## Process operations
- PR-12. Process operations are host calls, not synchronized state.
- PR-44. Host calls are separate typed calls with exact records of the table; no call combines write, resize, or signal.
| Host call | Request record | `ok` payload |
|---|---|---|
| `process.spawn` | `{ template: string, size: Size }` | `ProcRef` |
| `process.write` | `{ proc: ProcRef, bytes: bytes }` | unit |
| `process.resize` | `{ proc: ProcRef, size: Size }` | unit |
| `process.signal` | `{ proc: ProcRef, signal: Signal }` | unit |
| `process.finish` | `{}` | unit |
- PR-45. `write` carries at most `MAX_INTENT_BYTES` bytes and the host alone holds pending input per process up to `PROC_INPUT_QUEUE_MAX_BYTES`, or `PROC_INPUT_RESERVE_BYTES` (16 KiB) less for a `process-event` write so program replies leave room for typed input; excess replies `write_too_large` or `input_full` without enqueue, and after commit the host sends one `Input` frame per process at a time awaiting daemon `InputAck`.
- PR-46. Pending input drains to the PTY in FIFO order with each daemon `InputAck` releasing host capacity, a daemon `Error` for `Input` drops that process's remaining queue and surfaces through its exit or process-gone path, and `resize` changes PTY size and journals one resize record.
- PR-47. For one instance, host calls, intents, and process events execute FIFO in one runner transaction at a time; no two transactions overlap.
- PR-48. Host calls made inside a transaction become effects executed in call order only after successful state commit; a failed transaction discards them.
- PR-64. Within a transaction the host reserves each `process.spawn` result `{ proc, epoch }`: `proc` is the smallest positive u64 absent from the instance process table and pending reservations, including exited records, and `epoch` is one plus the maximum epoch among those records and reservations or 1 when empty.
- PR-65. A failed transaction discards reservations and sends no effect, while a committed transaction sends `Spawn` with host-expanded argv, env, cwd, template, reserved ProcRef, and Size; a daemon error or `Spawned` mismatch discards remaining effects, marks the instance failed, and never retries.
- PR-66. The daemon owns process records and pids, requires `Spawned` to echo journal, proc, epoch, template, and pid, stores template for replay identity, and rejects duplicate proc as `spawn_failed` or non-increasing epoch as `stale_epoch`.
- PR-49. A `ProcRef` resolves only in the target instance, and every process host call maps failures through the `ProcessError` condition table.
| `ProcessError` | Condition |
|---|---|
| `no_grant` | Instance has no process grant, is viewer-only, or runs api 1.0.0 |
| `unknown_template`, `invalid_template` | Template name is absent, or expansion violates bounds, reserved env, argument, or cwd rules |
| `unknown_proc`, `stale_epoch`, `process_gone` | Proc id is absent, epoch differs from the current process record, or the proc exited or failed to become live |
| `size_out_of_range`, `write_too_large`, `input_full`, `limit_reached`, `spawn_failed`, `closing` | Size is outside bounds, write exceeds `MAX_INTENT_BYTES`, pending input exceeds `PROC_INPUT_QUEUE_MAX_BYTES`, table holds `PROC_SLOTS` processes, daemon spawn failed, or instance is closing or failed |
- PR-50. `finish` requests termination of the runner's own instance, and the host applies the close rule after commit.
- PR-13. `write` is the normal path for terminal input.
- PR-14. Echo and other output return as process output; the viewer never predicts them.
- PR-15. No operation reaches another instance's processes.
- PR-51. v1 spawn templates are PTY-only with stdout and stderr merged into one stream; each output record carries at most `PROC_OUTPUT_CHUNK_MAX_BYTES` bytes and maps to one output `ProcessEvent`, whose encoding fits `MAX_PROCESS_EVENT_BYTES`, and chunk plus `Entry` envelope fits `MAX_FRAME_LEN`.
- PR-16. Raw process output does not synchronize to viewers.
- PR-17. The runner converts output, resize, and exit events into its typed-delta state tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- PR-18. App-state sync journal retention, trimming, and resume follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md); the process journal of PR-52 is local to the worker and never synchronized.
## Recovery journal
- PR-34. The worker keeps a bounded canonical output journal for every live process session; the journal is a platform input for recovery, not synchronized viewer state.
- PR-35. Every journal record carries process id, process-session epoch, contiguous sequence, event kind, and payload or status.
- PR-36. A runner restart rebuilds private runtime state from committed app state plus the retained output tail or a checkpoint declared by the app spec.
- PR-37. If retained output cannot reconstruct the exact private state and no valid checkpoint exists, the host marks the runner failed or degraded; it never fabricates a guessed state.
- PR-38. A runner restart inside a live owner does not change the sync stream incarnation; an owner restart allocates a new incarnation and makes replicas resynchronize from a snapshot.
- PR-39. A process restart creates a new process-session epoch; output from the old epoch never replays into the new process.
- PR-52. A retained record is `{ offset: u64, seq: u64, proc: ProcRef, event }` whose stored bytes are canonical postcard of `{ seq, proc, event }`, with `event` `0 = output(bytes)`, `1 = exit(ExitStatus)`, or `2 = resize(Size)`; `seq` is contiguous per journal, `offset` is the record's start byte, and `end_off` advances by the stored byte length.
- PR-53. The worker opens every journal with budget `PROC_OUTPUT_TAIL_MAX_BYTES`, so retained suffix `[start_off, end_off)` fits that bound, oldest records drop first at record boundaries, and a subscriber behind `start_off` receives one `Gap{new_start}` then the oldest retained record.
- PR-54. The host delivers records in `seq` order as `ProcessEvent` values without reordering across intents; a full `PROC_HOST_QUEUE_LEN` queue pauses reading, and trim past the cursor produces `Gap`.
- PR-55. R9 defines no app checkpoint format and terminal declares none; recovery replays every retained record whose `(proc, epoch)` matches a daemon process table record, live or exited, in seq order, into a fresh runner from initial state with write, resize, and signal effects dropped and finish deferred per WH-57.
- PR-56. Replay is exact only when `start_off = 0`, no `Gap` occurs, every process table record is mapped, and each replay spawn matches its mapped record's template name in ascending proc order, yielding phase `running`; an unmapped process table record, a template mismatch, or recovered bytes differing from committed state fails recovery as `failed`.
- PR-67. Valid replay with `start_off > 0` or a `Gap` enters `running` first and then transitions to `degraded` per WH-28, while a trap, invalid state, or template mismatch yields `failed`.
- PR-68. Retained records whose `(proc, epoch)` is absent from the current daemon process table are ignored, so an old epoch never replays into a new process.
- PR-57. The platform never auto-respawns an exited process; only a later runner `process.spawn` in a live transaction starts a new session with a new `ProcRef` epoch.
- PR-58. Shell exit triggers runner `finish`; after commit, including replay-recorded finish after recovery registration, the host sends `SIGHUP` to remaining processes, waits for exit, then removes the instance and its placements per [14-workspace.md](14-workspace.md).
- PR-59. `latticed` restart with a live daemon keeps processes, journals, and epochs, and rebuilds the same-`iid` runner from PR-55 under a fresh stream incarnation snapshot.
## Process ownership and runner presence
- PR-19. A process started manually inside a shell belongs to that shell's instance.
- PR-20. No app attaches to another instance's process tree.
- PR-21. Instances share no memory, state, journal, or processes.
- PR-22. Worker `app-state` directory scoping does not weaken process isolation.
- PR-23. The platform never treats a manually started agent CLI as a managed coding agent.
- PR-60. Each child starts in a new POSIX session and process group with the PTY slave as controlling terminal, so instance ownership is session membership rather than OS ancestry queries.
- PR-24. A normal app has a worker runner.
- PR-25. Manifest `runner = "none"` creates a viewer-only app.
- PR-26. A viewer-only instance has no worker runner WASM store.
- PR-27. Its project binding and declared ports survive restart.
- PR-28. When a later schema defines non-empty create params, they remain visible through platform instance metadata.
- PR-61. A viewer-only instance has no runner, receives no process grant, and can never spawn processes; a 1.0.0 component importing process capability fails instantiation per WR-19 and WA-2.
## Instance lifecycle
| Phase | Meaning |
|---|---|
| `starting` | Package loading, runner start, or journal recovery running |
| `running` | Runner is live and exact |
| `degraded` | Runner is live after replay of a Gap or dropped journal prefix |
| `failed` | Runner trapped, exceeded limits, lost its process daemon, or could not restore |
| `closing` | Close, kill, or finish waiting for process exit |
- PR-29. `close` sends `SIGHUP` to every process of the instance using the daemon per-journal close operation.
- PR-30. The host waits until all instance processes exit using the daemon per-journal wait operation.
- PR-31. `kill` sends `SIGKILL` through the daemon kill mode; it is a distinct explicit action.
- PR-32. A failed instance remains visible until termination or mode-specific reconciliation.
- PR-33. A runner can request its own termination; terminal uses this when its shell exits.
- PR-62. Close and kill add no process error vocabulary: app clients see `InstanceError` of [00-instance-rpc.md](00-instance-rpc.md) for instance actions and `ProcessError` for process host calls.
- PR-63. Duplicate close is idempotent, and a failed instance stays present until close, kill, or mode reconciliation removes it.
| Constant | Meaning | Value |
|---|---|---|
| `MAX_PTY_COLS`, `MAX_PTY_ROWS`, `MAX_SPAWN_TEMPLATES`, `MAX_SPAWN_NAME_BYTES`, `MAX_SPAWN_ARGS`, `MAX_SPAWN_ARG_BYTES`, `MAX_SPAWN_ENV_VARS`, `MAX_SPAWN_ENV_BYTES`, `PROC_INPUT_QUEUE_MAX_BYTES`, `PROC_HOST_QUEUE_LEN`, `MAX_PROCESS_EVENT_BYTES` | PTY, spawn, input, host queue, and event bounds | code const |
| `PROC_OUTPUT_CHUNK_MAX_BYTES`, `PROC_OUTPUT_TAIL_MAX_BYTES` | largest output payload per record and event; exact retained output-tail bound per journal | 16 KiB (16384); 16 MiB (16777216) |
## Open questions
- TBD: what typed create-parameter encoding and template hole syntax replace the empty v1 params?
- TBD: what app-declared checkpoint format, if any, should replace full journal replay?
- TBD: after `input_full` refuses a chunk, a smaller later chunk can still fit, so a truncated command could run; what must refuse or hold the later input?
