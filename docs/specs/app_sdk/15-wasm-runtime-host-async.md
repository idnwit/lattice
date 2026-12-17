# WASM runtime async host mediation

Status: draft
Owns: host transactions and mediation for 1.3.0 async runner exports: export sequences, state and delta commits, query discard, process effects, capability calls, failure counts, and cancellation.

Abstract: this child of [15-wasm-runtime-host.md](15-wasm-runtime-host.md) applies the runner transaction table to 1.3.0 async exports. Export sequences, state validation, and delta rules stay owned by the parent. [15-wasm-runtime-async.md](15-wasm-runtime-async.md) owns stages and limits.

## Async transactions
| Transaction | Required async sequence | Success condition |
|---|---|---|
| initialization | `init` future resolves ok → `state` future → validation → tip-0 registration | Valid tip-0 state is registered |
| recovery | `load` future resolves ok → `state` future → validation → equality check | Post-load bytes equal committed input |
| intent | `intent` future resolves → `state` future → validation → optional `state-delta` future → commit decision | Valid success or no-mutation guest error |
| process-event | `process-event` future resolves → `state` future → validation → optional `state-delta` future → commit decision | Valid success or no-mutation guest error |
| query | `query` future → `state` future → equality check | Response bounded and state unchanged |

- WH-79: The host awaits each async export future to resolution before starting the next export of that instance.
- WH-80: An async initialization, recovery, intent, or process-event transaction succeeds only after its required `state` future resolves and passes validation.
- WH-81: A guest app-error from an async export aborts that transaction, commits nothing, discards process effects, and still requires the post-export `state` read before closing.
- WH-82: An error result from async `intent` requires post-error state bytes equal to the last committed bytes, or the transaction fails as post-error mutation.
- WH-83: A non-empty `state-delta` from an async transaction commits only under WH-51 and WH-52.
- WH-84: An async recovery `state` future must return bytes exactly equal to the committed input before recovery succeeds.
- WH-85: An async `query` future that returns guest error resets the call and still requires an unchanged post-query `state` read.
- WH-86: An async `query` response over `MAX_QUERY_RESPONSE_BYTES` fails the transaction as `invalid-encoding` with no response.

## Process effects and capabilities
- WH-87: The host records process host calls during async exports in call order and executes them only after a successful state commit.
- WH-88: A failed, trapped, timed-out, or cancelled async transaction discards all recorded process effects and reservations.
- WH-89: A `query` export runs a discard-mode process transaction, and every recorded effect and reservation is aborted after the query.
- WH-90: Async `fs` and `net` calls execute during the allowed stages of WR-78 and return typed capability errors without charging runner failure counts.
- WH-91: A filesystem or network side effect performed during a failed transaction is not rolled back, even when a blocking provider syscall was already started before cancellation or timeout; apps treat it as external I/O.
- WH-92: A protocol-level capability call is permitted only during its owning export future, and no capability call runs after export resolution.

## Failure, timeout, and cancellation
- WH-93: A trap, fuel exhaustion, or wall-time expiration during an async export marks the instance dead and advances the runner failure count once for that transaction.
- WH-94: A failed async transaction increments the failure count once per WR-53, and host commit failures follow WH-40 without charging guest failures.
- WH-95: A caller reset or close suppresses only the caller-visible response, and the already-started async transaction completes or fails its commit decision; dropping the host export future is cancellation under WH-88 and WR-89.
- WH-96: An async capability typed error is part of a normal guest result and never increments the failure count.
- WH-97: At `MAX_CONSECUTIVE_RUNNER_FAILURES` the host stops re-instantiating and enters phase `failed` per WR-55.
- WH-98: After an async transaction leaves committed state unchanged, the host commits no delta and advances no sequence.

## Delivery scope
- WH-99: Worker host wiring compiles 1.3.0 runner packages with the async engine and manifest-derived `AsyncRunnerGrants`, then instantiates one `PolicyFsHost` and `PolicyNetHost` provider pair and the process host port per instance context.
- WH-100: A valid 1.3.0 manifest no longer fails as unsupported; a component importing an ungranted capability interface still fails closed at compile or instantiation per WR-19 and WA-2.
- WH-101: The synchronous app-host driver owns one dedicated runner thread per instance, which creates one current-thread tokio runtime and holds the live instance, receives serialized commands over bounded channels, and blocks the caller only for each synchronous reply; dropping the driver closes the command channel and joins the thread after the instance and runtime drop.
- WH-102: A 1.3.0 component never falls through to the 1.2.0 sync world, and worker host tests cover capability permissions, query, recovery, failure budget, and process spawn through the real async fixtures.

## Open questions
- TBD: should a wall-time timeout during an idle host call consume the same failure budget as a guest trap on every recovery policy?
