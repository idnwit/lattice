# Process

Status: draft
Owns: the app-facing process contract: spawn templates, process operations, lifecycle, and instance termination.

Abstract: a runner drives processes only through declared manifest templates and host calls. Process output reaches viewers only as committed app state in the typed-delta tree of [../core/04-sync-protocol.md](../core/04-sync-protocol.md). Port substitution rules live in [06-ports.md](06-ports.md).

```mermaid
flowchart LR
    viewer["viewer"] -- "intent (rpc)" --> runner["runner"]
    runner -- "host call" --> host["worker process host"]
    host -- "output/exit events" --> state["typed-delta state tree"]
    state -- "sync" --> viewer
```

- PR-1. A process belongs to exactly one app instance.
- PR-2. A runner spawns only commands declared in manifest `[[spawn]]` templates.
- PR-3. Template arguments are fixed except typed parameter and port holes.
- PR-4. Process output returns into app state, never directly to viewers.
- PR-5. `latticed` restart does not kill worker processes.
- PR-6. Closing an instance stops its processes and then removes the instance.
- PR-7. Force kill is explicit user intent; the platform never escalates automatically.

## Manifest spawn templates

```toml
[[spawn]]
name = "server"
argv = ["npm", "run", "dev", "--", "--port", "{port.web}"]
env = { NODE_ENV = "development" }
```

| Hole | Source | Rules |
|---|---|---|
| `$SHELL` | Worker login shell | Only legacy shell expansion; fallback `/bin/sh` |
| `{port.<name>}` | Allocated manifest port | Per [06-ports.md](06-ports.md) |
| params holes | Typed create params | TBD: What are the exact syntax and validation rules? |

- PR-8. Template `argv` is fixed by the manifest.
- PR-9. Runner input never concatenates unrestricted strings into `argv`.
- PR-10. The default working directory of a project-bound instance is the bound project root per [04-fs.md](04-fs.md); for a worker-mode instance it is a platform-owned per-instance scratch directory.
- PR-11. A runner chooses only among declared templates at runtime.
- TBD: Does an empty explicit `cwd` param override the project-root default?
- TBD: Does a template declare `io = pty | pipes | none`?

## Process operations

| Operation | Meaning |
|---|---|
| `spawn(template)` | Start a declared process |
| `write(proc, bytes)` | Write process input |
| `resize(proc, size)` | Resize a PTY |
| `signal(proc, signal)` | Send a signal |

- PR-12. Process operations are host calls, not synchronized state.
- PR-13. `write` is the normal path for terminal input.
- PR-14. Echo and other output return as process output; the viewer never predicts them.
- PR-15. No operation reaches another instance's processes.
- TBD: What host rpc methods carry process operations, and what are their ordering guarantees?
- TBD: Does one write operation govern resize and signal, or do those need separate methods?

## Output and state

- PR-16. Raw process output does not synchronize to viewers.
- PR-17. The runner converts output and exit events into its typed-delta state tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- PR-18. Journal retention, trimming, and resume follow [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
- TBD: Should standard output and standard error be distinct process streams?

## Recovery journal

- PR-34. The worker keeps a bounded canonical output journal for every live process session; the journal is a platform input for recovery, not synchronized viewer state.
- PR-35. Every journal record carries process id, process-session epoch, contiguous sequence, event kind, and payload or status.
- PR-36. A runner restart rebuilds private runtime state from committed app state plus the retained output tail or a checkpoint declared by the app spec.
- PR-37. If retained output cannot reconstruct the exact private state and no valid checkpoint exists, the host marks the runner failed or degraded; it never fabricates a guessed state.
- PR-38. A runner restart inside a live owner does not change the sync stream incarnation; an owner restart allocates a new incarnation and makes replicas resynchronize from a snapshot.
- PR-39. A process restart creates a new process-session epoch; output from the old epoch never replays into the new process.
- TBD: What are the exact journal record schema, checkpoint format, bounds, and delivery ordering between `latticed-proc`, the worker host, and the runner?

## Process ownership

- PR-19. A process started manually inside a shell belongs to that shell's instance.
- PR-20. No app attaches to another instance's process tree.
- PR-21. Instances share no memory, state, journal, or processes.
- PR-22. Worker KV sharing does not weaken process isolation.
- PR-23. The platform never treats a manually started agent CLI as a managed coding agent.
- TBD: How are process trees attributed on operating systems without reliable ancestry queries?

## Runner presence

- PR-24. A normal app has a worker runner.
- PR-25. Manifest `runner = "none"` creates a viewer-only app.
- PR-26. A viewer-only instance has no worker runner WASM store.
- PR-27. Its project binding and declared ports survive restart.
- PR-28. When a later schema defines non-empty create params, they remain visible through platform instance metadata.
- TBD: Can a viewer-only instance spawn processes later or is process use impossible?

## Instance lifecycle

| Phase | Meaning |
|---|---|
| `starting` | Package loading or runner start running |
| `running` | Runner is live |
| `degraded` | State sync hit a journal gap per [../core/04-sync-protocol.md](../core/04-sync-protocol.md) |
| `failed` | Runner trapped, exceeded limits, or could not restore |
| `closing` | Close, kill, or finish is waiting for process exit |

- PR-29. `close` sends `SIGHUP` to every process of the instance.
- PR-30. The host waits until all instance processes exit.
- PR-31. `kill` sends `SIGKILL`; it is a distinct explicit action.
- PR-32. A failed instance remains visible until termination or mode-specific reconciliation.
- PR-33. A runner can request its own termination; terminal uses this when its shell exits.
- TBD: What host call or state-node mechanism carries a runner's termination request?
- TBD: Which close and kill errors are exposed to app clients?

## Open questions

- TBD: What are the exact `ProcRef`, `ExitStatus`, signal, and size types?
- TBD: What is the maximum size and rate of one `write` operation?
- TBD: Can a runner restart a crashed declared process without user action?
- TBD: What is the spawn template syntax for parameter substitution?
