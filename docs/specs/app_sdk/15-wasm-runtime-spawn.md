# WASM runtime guest task spawning

Status: draft
Owns: guest task spawn semantics, `JoinHandle`, per-export task lifetime, cancellation and join at export end, and spawn bounds.

Abstract: a 1.3.0 runner export may spawn guest tasks that run concurrently with the active async export computation. Spawned tasks belong to that export and never outlive it. This spec fixes their scope, ordering, cancellation, join, and failure behavior.

```mermaid
sequenceDiagram
    participant Host
    participant Export as guest export task
    participant Spawn as spawned task
    Host->>Export: call async export
    Export->>Spawn: spawn(future)
    Export->>Spawn: poll concurrently at await points
    Export->>Spawn: cancel and join at export return
    Export-->>Host: export result
```

## Task scope
- SPAWN-1: A spawned task belongs to the active async export computation and runs only while that export task is polled.
- SPAWN-2: Spawned tasks are polled concurrently with the export future and with each other, and the guest remains single-threaded.
- SPAWN-3: One export holds at most `MAX_GUEST_SPAWNED_TASKS` live spawned tasks, and a further spawn fails with `spawn.limit_reached`.
- SPAWN-4: Spawning outside an active async export fails with `spawn.no_active_export`.
- SPAWN-5: Every export starts a fresh empty task scope and closes it before returning its result to the host.
- SPAWN-6: Spawned tasks are cooperative, and cancellation takes effect at the next await point of the task.

## Handle semantics
- SPAWN-7: `spawn(future)` returns a `JoinHandle` or a typed spawn error.
- SPAWN-8: Awaiting a `JoinHandle` yields the task output as `some(value)` or `none` when the task was cancelled or terminated without a result.
- SPAWN-9: Cancelling a `JoinHandle` requests cancellation, and awaiting the handle afterward still yields `some(value)` if the result was already produced.
- SPAWN-10: Dropping a `JoinHandle` detaches the handle only, and the task stays in the export scope until export end.
- SPAWN-11: A spawned task is not a daemon task, and no task may survive its export invocation.

## Export end and failure
- SPAWN-12: When the export future finishes, the SDK cancels every remaining spawned task and joins them before the export returns its result.
- SPAWN-13: When the host drops or cancels the export task, the SDK aborts all scoped tasks and drops their futures.
- SPAWN-14: A spawned task never yields a result after its export has returned.
- SPAWN-15: A guest task may call platform capabilities only during the active export stage rules of [15-wasm-runtime-async.md](15-wasm-runtime-async.md).
- SPAWN-16: A host timeout, trap, or dead instance drops the store, which cancels every guest task in that instance.
- SPAWN-17: The runner state cell is exclusive to the active export method, and spawned tasks use capability calls, messages, or values they own.
- SPAWN-18: A task that never reaches an await point blocks that export until fuel or wall-time interruption, and the host never hangs.
- SPAWN-19: The host never polls any guest task outside an export invocation.

| Constant | Meaning | Value |
|---|---|---|
| `MAX_GUEST_SPAWNED_TASKS` | Largest live spawned tasks in one export scope | code const |

## Invariants
- SPAWN-20: No spawned task runs after its owning export returns or is cancelled (SPAWN-12, SPAWN-13, SPAWN-16).
- SPAWN-21: The number of live spawned tasks in one export never exceeds `MAX_GUEST_SPAWNED_TASKS` (SPAWN-3).
- SPAWN-22: Every spawn call outside a closed scope returns `spawn.no_active_export` (SPAWN-4).
