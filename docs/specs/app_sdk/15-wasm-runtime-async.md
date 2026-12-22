# WASM runtime async runner execution

Status: draft
Owns: 1.3.0 async runner export invocation: serialization, stages, capability availability, query discard semantics, fuel and wall limits across awaits, cancellation, failure counts, and no background mutation.

Abstract: a 1.3.0 runner exposes the same export names as 1.2.0 with async-lifted signatures, and a 1.4.0 runner adds `tick` and `timer-host`. The host serializes one export per instance and drives it through the component-model async event loop. This child of [15-wasm-runtime.md](15-wasm-runtime.md) owns execution rules for those exports.

## Invocation and stages
- WR-74: Version 1.3.0 selects the async runner world of [15-wasm-runtime-wit-1-3.md](15-wasm-runtime-wit-1-3.md), the async engine accepts 1.3.0 components with `concurrency_support` enabled, and worker host wiring compiles, instantiates, and drives them through the async engine and its serialized synchronous driver adapter on one dedicated runner thread per instance.
- WR-75: The host invokes exactly one export of one instance at a time, never concurrently, never nested, and never re-entrantly.
- WR-76: The stage of an invocation is one of `idle`, `init`, `load`, `intent`, `tick`, `state`, `state-delta`, `process-event`, or `query`.
- WR-77: The host sets the active stage and clears it to `idle` when the export future resolves or traps; dropping the export future before resolution marks the instance dead.
- WR-78: Host capability calls execute only while their owning export future is active, and calls after resolution see no authority.

## Capability stages
| Export stage | `fs` read | `fs` write | `net` | `timer` sleep | `timer` clock | process host |
|---|---|---|---|---|---|---|
| `init`, `load`, `intent`, `tick`, `process-event` | allowed | allowed | allowed | allowed | allowed | transaction rules |
| `query` | allowed | denied | denied | denied | allowed | discarded effects |
| `state`, `state-delta` | denied | denied | denied | denied | denied | denied |
| `idle` | denied | denied | denied | denied | denied | denied |

- WR-99: Once no export is running, closing an instance waits at most `RUNNER_CLOSE_TIMEOUT` (1000 ms) for provider syscalls still in progress and then abandons them, so a syscall whose guest timeout already elapsed never blocks instance close or worker shutdown.
- TBD: which deadline ends an export that awaits a stalled provider call without a guest timeout? Until then such an export blocks close and shutdown.
- WR-97: Version 1.4.0 selects the async runner world of [15-wasm-runtime-wit-1-4.md](15-wasm-runtime-wit-1-4.md) and links `timer-host` per [04-timer.md](04-timer.md).
- WR-98: A `tick` export runs serialized with all other exports under WR-75 and commits state changes under the same transaction rules as `intent`.

- WR-79: A capability call outside its allowed stage returns the typed capability `denied` error and never traps the guest.
- WR-80: A `query` export runs with a discard-mode process transaction, and its recorded process effects and reservations are aborted after the export.
- WR-81: A `query` export never commits state, advances the stream sequence, or mutates filesystem contents through the capability.
- WR-82: Read-only filesystem calls during `query` execute directly and are not rolled back.

## Limits across awaits
- WR-83: Each export invocation resets fuel once before its future starts, and fuel accounts for all wasm execution across awaits.
- WR-84: Each export invocation arms one wall-clock backstop across the whole future, including time spent awaiting host calls.
- WR-85: Exhausting fuel, wall time, or memory ends the invocation as `trap` and marks the instance dead.
- WR-86: A timed-out or trapped instance drops its store, which cancels every pending host future and guest task.
- WR-87: A dead instance refuses all later exports with `dead` until host re-instantiation.
- WR-88: The host never retries a timed-out or trapped export on the same instance.

## Cancellation and outcome
- WR-89: Dropping or cancelling an export future cancels its pending capability operations, closes handles opened during it, aborts its process transaction, and marks the instance dead so later exports fail with `dead`.
- WR-90: A guest app-error is a validated bounded string and leaves committed state unchanged.
- WR-91: A successful export reads `state` once in the same serialized order as the transaction table of [15-wasm-runtime-host-async.md](15-wasm-runtime-host-async.md).
- WR-92: No guest task or host capability operation may mutate state after its export returns.
- WR-93: Each failed export transaction increments the runner failure count once under WR-53, and a capability typed error never increments it.
- WR-94: A successful initialization, recovery, or intent transaction resets the failure count only after its host commit completes.
- WR-95: A capability error returned as a typed `fs-error` or `net-error` is a normal guest result and never changes the failure count.
- WR-96: Cancellation is best-effort for an operation already inside a blocking provider syscall: dropping the future cancels pending awaits and closes handles, while a filesystem or network side effect already started by the provider is not rolled back per WH-91.
