# WASM runtime
Status: draft
Owns: the platform-neutral WASM ABI contract for apps: package identity, versioned worlds, export lifecycle, data encoding boundary, capability evolution, sandbox semantics, and failure classes.
Abstract: apps compile to WASM components with WIT-described interfaces, one package carrying separate viewer and runner worlds. State and intent payloads are bounded opaque bytes whose schema the app spec owns; trees and events follow [01-view-tree-encoding.md](01-view-tree-encoding.md) and [02-input-events.md](02-input-events.md). The exact WIT text and ABI value bounds live in [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md), and host mediation lives in [15-wasm-runtime-host.md](15-wasm-runtime-host.md). Capabilities are additive granted imports only, ambient authority never exists, toolchain choices stay outside this spec, and 1.3.0 async execution lives in [15-wasm-runtime-async.md](15-wasm-runtime-async.md).

```mermaid
flowchart LR
    pkg["package lattice:app"] --> viewer["world viewer: load, render, handle, settings"]
    pkg --> runner["world runner: init, load, intent, state, delta, events"]
    viewer -- "host call: settings/effects" --> deck["deck host"]
    runner -- "state/delta" --> sync["../core/04-sync-protocol.md"]
```

## Package and versioning
- WR-1: The WIT package id is `lattice:app`, versioned by semantic version.
- WR-2: Each version defines exactly two worlds: `viewer` and `runner`.
- WR-3: Each module of a package targets exactly one world: the viewer module targets `viewer`, the runner module targets `runner`.
- WR-4: The worker host accepts manifest-declared `lattice:app` versions 1.0.0, 1.1.0, 1.2.0, 1.3.0, and 1.4.0 using their exact worlds; 1.3.0 and 1.4.0 runners execute through the async engine and its worker host wiring per [15-wasm-runtime-async.md](15-wasm-runtime-async.md) and [15-wasm-runtime-host-async.md](15-wasm-runtime-host-async.md).
- WR-5: Later minor versions add exports or interfaces, and 1.3.0 keeps 1.2.0 export names and value types while lifting runner exports async per WR-74.
- WR-6: Refusal is fail-closed: a component outside the version range, missing or mistyping a required export, or requiring any ungranted import never instantiates, and the host ignores exports it does not know.
- WR-61: Version 1.1.0 adds process and viewer capability interfaces and new exports, 1.2.0 adds runner-only `fs-host`, 1.3.0 adds async `fs-async-host` and `net-host` plus async runner exports, and 1.4.0 adds `timer-host`, `tick`, and `fs-async-host.statvfs` while frozen packages stay unchanged.

## World exports
- WR-7: Viewer exports are pure; they perform no I/O and no host mutation, except declared local effects invoked from `handle`.
- WR-62: In 1.1.0 viewer `render` invokes no host call; `settings-changed` fetches the settings snapshot, `load` may queue queries, `handle` may invoke effects or queue queries, and `query-result` processes query responses and may invoke effects or queue queries.
- WR-8: `handle` returns viewer actions carrying an action segment and bounded payload bytes.
- WR-44: The action segment is only the final `<action>` of PM-7 of [13-platform-methods.md](13-platform-methods.md), never the full wire method.
- WR-45: The deck host adds the viewer instance's application id and `iid` when forming the wire method.
- WR-9: Viewers never mutate shared state directly.
- WR-10: Full-state load and read remain the base contract; 1.1.0 adds runner `state-delta` returning an optional exact op batch used only after host validation, with `IntentResult` unchanged.
- WR-11: The host may discard and re-create a viewer instance at any time, reloading full state.
- WR-30: In schema/ABI v1 runner `init` params are exactly zero bytes because non-empty create parameters are undefined, and they are not serialized shared state.
- WR-31: Runner `state` output and runner or viewer `load` input are the canonical encoding of the complete root `Node` of the owning instance state stream.
- WR-32: The host invokes viewer `load` once after instantiation and again after every committed state update.
- WR-63: A 1.1.0 viewer receives `settings-changed` once after `load` and whenever resolved settings bytes change, before the next `render`.

## Invocation order and liveness
- WR-33: Invocations of one instance serialize strictly: never concurrent, never nested, never re-entrant.
- WR-64: For one instance, intents and process events share one FIFO order; host process effects run in call order after a successful transaction commit.
- WR-34: Viewer `load` completes before any other export of that viewer instance runs.
- WR-59: The host invokes `render` after every successful `load` and whenever `RenderEnv` changes, except that it may skip render while neither a main-surface placement nor a focus-visible extension surface exists, and then render the latest state with the current environment when one appears.
- WR-65: After a successful 1.1.0 `settings-changed`, the host invokes `render` as for a changed environment.
- WR-41: The host invokes exactly one of runner `init` for a new instance or runner `load` for recovery as first export, except 1.1.0 journal recovery starts `init` then replays journal events before any other export.
- WR-42: Recovery `load` receives the last committed canonical state bytes.
- WR-43: No other runner export runs before the initialization or recovery transaction succeeds per [15-wasm-runtime-host.md](15-wasm-runtime-host.md).
- WR-35: `state` reflects exactly the effects of all successful intent and process-event transactions in their invocation order.
- WR-36: The host invokes `handle` exactly once per delivered input event, in input order per [02-input-events.md](02-input-events.md).
- WR-46: The host sends actions returned by one `handle` invocation in list order.
- WR-47: For one instance, the host sends intents in order without awaiting responses, per [15-wasm-runtime-intent-stream.md](15-wasm-runtime-intent-stream.md).
- WR-48: Intents for different instances carry no ordering requirement.
- WR-37: Every invocation is fuel-bounded, so a non-terminating guest ends as a trap, never as a host hang.
- WR-66: Fuel and wall-clock limits apply to every runner and viewer export, including 1.1.0 additions, and host queues are bounded by `PROC_HOST_QUEUE_LEN` of [03-process.md](03-process.md).

## Data encoding boundary
- WR-12: State, intent, parameter, event, tree, action, delta, settings, and effect payloads are opaque byte sequences bounded per [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md).
- WR-13: App-owned payload schemas belong to each app's own spec, and the platform never inspects their application meaning.
- WR-14: View-tree nodes encode per [01-view-tree-encoding.md](01-view-tree-encoding.md); input events encode per [02-input-events.md](02-input-events.md).
- WR-60: Bytes returned by `render` enter the VE-29 two-phase gate of [01-view-tree-encoding.md](01-view-tree-encoding.md), so oversized, malformed, or incompatible tree bytes follow VE handling rather than ABI `invalid-encoding`.
- WR-15: Bytes crossing the ABI copy; neither side shares memory or passes handles.
- WR-16: Values the platform interprets are typed WIT and values the app owns are opaque bytes, partitioned per [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md).
- WR-67: 1.1.0 process events are typed WIT records with opaque output bytes; settings snapshots, effect payloads, query requests, and query responses are canonical postcard bytes owned by their capability specs.

## Capability evolution
- WR-17: Capabilities are optional WIT imports a component declares; the host supplies only what it grants.
- WR-18: New capability interfaces are additive in minor versions; a component without them still runs.
- WR-19: A component importing an ungranted capability fails to instantiate with a clear error.
- WR-20: Version 1.0.0 has no capability import; 1.1.0 adds process and viewer host imports; 1.2.0 adds read-only `fs-host`; 1.3.0 adds async `fs-async-host` and `net-host`, while `ports`, `metrics`, `app-state` fs scopes, and `1.4.0` `effects` declarations remain future additions.
- WR-21: Ambient authority is forbidden: nothing is available unless explicitly imported and granted.
- WR-68: For built-in trusted packages, the host grants process interfaces only with `[[spawn]]`, viewer `settings-host` only with `[settings.*]`, viewer `query-host` only with `queries`, viewer `effects-host` at `api` `1.1.0`–`1.3.0` (requiring `1.4.0` manifest declaration in `1.4.0+`), `fs-host` only with 1.2.0 `fs-read` resources, and 1.3.0+ `fs`/`net` per PERM-27 of [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md).
- WR-69: A runner importing viewer interfaces, a viewer importing runner capability interfaces, or a component importing an undeclared capability fails instantiation as ungranted.

## Sandbox and resource limits
- WR-22: Version 1.3.0 still imports no WASI filesystem, socket, or clock interfaces.
- WR-23: The host enforces `MAX_GUEST_MEMORY_BYTES` per instance and `MAX_CALL_FUEL` with `MAX_CALL_TIME_MS` per invocation across awaits.
- WR-24: Exceeding a limit terminates the invocation, never the host.
- WR-25: Fuel is the deterministic execution bound; the wall-clock limit is host hardening only.

| Constant | Meaning | Value |
|---|---|---|
| `MAX_GUEST_MEMORY_BYTES` | largest linear memory of one component instance | code const |
| `MAX_CALL_FUEL` | fuel budget of one export invocation | code const |
| `MAX_CALL_TIME_MS` | wall-clock backstop of one export invocation | code const |
| `MAX_CONSECUTIVE_RUNNER_FAILURES` | re-instantiation budget for consecutive runner transaction failures | code const |
| `MAX_VIEWER_TRAPS` | cumulative trap budget of one logical viewer component instance | code const |

## Guest diagnostics
- WR-38: Version 1.2.0 has no guest diagnostic channel: no console, standard output, or logging import exists.
- WR-39: The error string of a failed result is the only guest-authored diagnostic, bounded by `MAX_ERROR_BYTES` of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md).
- WR-40: Trap diagnostics are host-generated and name the failure class.

## Failure semantics
| Failure | Meaning | Host behavior |
|---|---|---|
| `trap` | Guest trapped or exhausted memory, fuel, or time | Mark component instance dead; recovery follows transaction or viewer policy |
| `dead` | Instance marked dead | Refuse further calls until reloaded |
| `invalid-encoding` | Bytes fail contract validation | Reject; never crash the host |
| `app-error` | Guest returned a declared error string | Handled by the transaction or viewer policy |

- WR-26: Error classes are stable across versions; new classes append only.
- WR-27: A viewer app-error or trap never affects shared state.
- WR-49: A viewer `load` or `handle` failure or a `render` trap renders the affected surface as a failed or unavailable placeholder.
- WR-50: The host never retries identical viewer state or input in a loop.
- WR-51: Viewer recovery may follow later committed state, changed environment, or explicit host recreation.
- WR-52: Viewer re-creation after traps remains bounded by `MAX_VIEWER_TRAPS`.
- WR-56: The viewer trap count is cumulative for the logical viewer component instance of VT-29 of [01-view-tree.md](01-view-tree.md), persists across WASM re-instantiations, and is never reset by successful viewer exports.
- WR-57: Each viewer trap, including a `render` trap, increments the viewer trap count once.
- WR-58: At `MAX_VIEWER_TRAPS` the host stops viewer re-creation and keeps the failed placeholder.
- WR-28: A dead runner instance with committed state recovers by host re-instantiation followed by the recovery transaction.
- WR-29: Only a successful initialization, recovery, or intent transaction resets the runner failure count.
- WR-53: Every failed runner transaction increments that count once.
- WR-54: A successful `init` or `intent` export never resets the count when its containing transaction fails.
- WR-55: At `MAX_CONSECUTIVE_RUNNER_FAILURES` the host stops re-instantiating and the runner enters phase `failed` per [03-process.md](03-process.md).
- WR-70: A failed `process-event`, `state-delta`, `query`, or `settings-changed` export follows the same failure count and placeholder rules as its containing transaction or viewer.
- WR-71: An app query is a read-only one-shot call whose action name appears in manifest `queries`, dispatches to runner `query` instead of `intent`, and returns app-owned response bytes without state commit or process effects.
- WR-72: Every `fs-host` call must stay within the declared `fs-read` resource prefixes and project-root confinement of [04-fs.md](04-fs.md), or return `denied`.
- WR-73: A `fs-host` failure is a declared WIT `fs-error` result, never a WR-26 failure class, and costs no runner failure count.

## Open questions
- TBD: what bytes does viewer `load` receive for a viewer-only instance with no runner-owned state stream?
- TBD: should a later version reset the viewer trap budget after a stability window?
