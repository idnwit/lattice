# WASM runtime

Status: draft
Owns: the platform-neutral WASM ABI contract for apps: package identity, versioned worlds, export lifecycle, data encoding boundary, capability evolution, sandbox semantics, and failure classes.

Abstract: apps compile to WASM components with WIT-described interfaces, one package carrying separate viewer and runner worlds. State and intent payloads are bounded opaque bytes whose schema the app spec owns; trees and events follow [01-view-tree.md](01-view-tree.md) and [02-input-events.md](02-input-events.md). Capabilities are additive granted imports only, ambient authority never exists, and toolchain choices stay outside this spec.

```mermaid
flowchart LR
    pkg["package lattice:app"] --> viewer["world viewer: load, render, handle"]
    pkg --> runner["world runner: init, intent, state"]
    viewer -- "host translates actions to rpc intent" --> core["../core/03-rpc.md"]
    runner -- "state out" --> sync["../core/04-sync-protocol.md"]
```

## Package and versioning

- WR-1: The WIT package id is `lattice:app`, versioned by semantic version.
- WR-2: Each version defines exactly two worlds: `viewer` and `runner`.
- WR-3: One component may implement one or both worlds.
- WR-4: A host accepts a version range and refuses components outside it.
- WR-5: World definitions append or add interfaces only; existing exports never change shape within a major version.
- WR-6: TBD: what is the exact version range the v1 host accepts?

## World exports

| World | Export | Input | Output |
|---|---|---|---|
| `viewer` | `load` | Full state bytes | None or error |
| `viewer` | `render` | Render-environment record | Encoded view tree |
| `viewer` | `handle` | Encoded input event | Action list or error |
| `runner` | `init` | Create-parameter bytes | None or error |
| `runner` | `intent` | Method name plus payload bytes | None or error |
| `runner` | `state` | None | Full state bytes |

- WR-7: Viewer exports are pure; they perform no I/O and no host mutation.
- WR-8: `handle` returns viewer actions; each action is a method name plus bounded payload bytes, and the host translates them into rpc intent per [../core/03-rpc.md](../core/03-rpc.md).
- WR-9: Viewers never mutate shared state directly.
- WR-10: Full-state load and full-state read are the v1 contract; delta application is a later additive version.
- WR-11: The host may discard and re-create a viewer instance at any time, reloading full state.
- WR-30: Runner create parameters are opaque bytes owned by the app spec; they are not serialized shared state.
- WR-31: Runner `state` output and viewer `load` input are the canonical snapshot encoding of the owning instance state stream root.
- WR-32: The host invokes viewer `load` once after instantiation and again after every committed state update.
- WR-33: The render-environment record is the WIT representation of `RenderEnv` from [10-focus-composition.md](10-focus-composition.md), with instance and project references encoded as their directory identifier strings or absent.

## Data encoding boundary

- WR-12: State and intent payloads are opaque byte sequences with a bounded maximum length.
- WR-13: The payload schema belongs to each app's own spec; the platform never inspects payload content.
- WR-14: View-tree nodes encode per [01-view-tree.md](01-view-tree.md); input events encode per [02-input-events.md](02-input-events.md).
- WR-15: Bytes crossing the ABI copy; neither side shares memory or passes handles.
- WR-16: TBD: what are the exact byte limits for state, intent, and tree payloads?

## Capability evolution

- WR-17: Capabilities are optional WIT imports a component declares; the host supplies only what it grants.
- WR-18: New capability interfaces are additive in minor versions; a component without them still runs.
- WR-19: A component importing an ungranted capability fails to instantiate with a clear error.
- WR-20: v1 ships no capability imports: no process, filesystem, key-value, port, settings, or effect interfaces.
- WR-21: Ambient authority is forbidden: nothing is available unless explicitly imported and granted.

## Sandbox and resource limits

- WR-22: v1 imports no WASI filesystem, socket, or clock interfaces.
- WR-23: The host enforces memory, execution-time, and payload-size limits per invocation.
- WR-24: Exceeding a limit terminates the invocation, never the host.
- WR-25: TBD: what are the exact memory and time budgets per export?

## Failure semantics

| Failure | Meaning | Host behavior |
|---|---|---|
| `trap` | Guest trapped or exceeded resources | Mark instance dead; surface error |
| `dead` | Instance marked dead | Refuse further calls until reloaded |
| `invalid-encoding` | Bytes fail contract decode | Reject; never crash the host |
| `app-error` | Guest returned a declared error | Surface to product UI as data |

- WR-26: Error classes are stable across versions; new classes append only.
- WR-27: A trapped viewer never corrupts shared state, because state mutation flows only through runner intent.
- WR-28: A dead instance is recoverable by host re-instantiation with the last committed state.
- WR-29: TBD: how are consecutive trap counts escalated to product UI?

## Open questions

- TBD: what is the exact WIT text of the v1 worlds?
- TBD: how does the host detect liveness, and are exports re-entrant?
- TBD: which later version introduces delta state and which encoding?
- TBD: what logging or diagnostics may a guest emit without a capability?
