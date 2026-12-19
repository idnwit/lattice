# Asynchronous timer capability

Status: draft
Owns: the 1.4.0 async `timer` capability surface: sleeps, clocks, guest timing primitives, permission bounds, cancellation, and errors.

Abstract: the `timer` capability exposes host-backed monotonic and wall-clock reads plus bounded async sleeps to runners. It spawns no OS threads in WASM and requires a manifest `timer` grant for `sleep`. Clock reads are pure and stay available across active runner stages including `query` and `tick`. The WIT declarations live in [15-wasm-runtime-wit-1-4.md](15-wasm-runtime-wit-1-4.md) and stage rules live in [15-wasm-runtime-async.md](15-wasm-runtime-async.md).

## Surface

| WIT method | Type | Behavior |
|---|---|---|
| `sleep(duration-ms)` | async | Resolves after at least `duration-ms` milliseconds on the host monotonic clock |
| `now-monotonic-ms()` | sync | Returns monotonic milliseconds since worker process start |
| `now-wall-ms()` | sync | Returns Unix epoch time in milliseconds |

| Guest SDK item (`lattice_app_guest::time`) | Kind | Behavior |
|---|---|---|
| `Delay` | `Future` | Resolves once when a `sleep` completes |
| `Interval` | `futures::Stream` | Yields ticks at a fixed period without OS threads |
| `sleep(duration)` | fn | Returns a `Delay` backed by `timer-host::sleep` |
| `interval(period)` | fn | Returns an `Interval` backed by repeated `sleep` calls |
| `timeout(duration, fut)` | fn | Races `fut` against `sleep(duration)` and cancels the loser |
| `now_monotonic_ms()` | fn | Calls `timer-host::now-monotonic-ms` |
| `now_wall_ms()` | fn | Calls `timer-host::now-wall-ms` |

## Rules

- TIMER-1: `timer-host::sleep` requires a declared `timer` capability grant in the package manifest.
- TIMER-2: `timer-host::now-monotonic-ms` never decreases within a worker process lifetime and ignores wall-clock jumps.
- TIMER-3: `timer-host::now-wall-ms` returns the host Unix epoch timestamp in milliseconds.
- TIMER-4: Guest timing primitives (`Delay`, `Interval`, `timeout`) use `futures-rs` traits and run solely on the host async timer with zero OS threads in WASM.
- TIMER-5: A `sleep` duration below the manifest `min_interval_ms` (default floor `100` ms) fails with `invalid-duration`.
- TIMER-6: When an instance already has `max_active` concurrent sleeps (default `16`), another `sleep` fails with `limit-reached`.
- TIMER-7: A `sleep` violation returns a typed `timer-error` and never traps the guest or increments the runner failure count.
- TIMER-8: During `query`, `state`, `state-delta`, or `idle`, `sleep` fails with `denied` per WR-78 through WR-82.
- TIMER-9: `now-monotonic-ms` and `now-wall-ms` are pure reads allowed during `init`, `load`, `intent`, `process-event`, `query`, and `tick`.
- TIMER-10: During `state`, `state-delta`, and `idle`, clock reads fail or remain unavailable with no authority per WR-78.
- TIMER-11: Dropping an export future or revoking the `timer` capability cancels every pending host sleep immediately per WR-86 and WR-89.
- TIMER-12: The export wall-clock backstop of WR-84 still bounds every export invocation across all awaited sleeps.
- TIMER-13: No timer wakeup or callback executes after its owning export resolves or traps per WR-92.

## Errors

| Error | Meaning |
|---|---|
| `denied` | Missing `timer` capability grant, disallowed stage, or revoked authority |
| `invalid-duration` | Requested duration violates `min_interval_ms` or the minimum floor |
| `limit-reached` | Active concurrent sleeps for the instance reached `max_active` |

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `TIMER_MIN_INTERVAL_FLOOR_MS` | Lowest permitted `min_interval_ms` and `tick_interval_ms` | 100 ms |
| `TIMER_DEFAULT_MAX_ACTIVE` | Default maximum concurrent sleeps per instance | 16 |

## Open questions
- TBD: should a future 1.x version expose a cancellable timer resource handle for sub-export deadline reuse?
