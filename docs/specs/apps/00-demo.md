# Demo app

Status: draft
Owns: the built-in worker-mode demo app used by the first end-to-end platform PoC, including the schema of its instance state stream family.

Abstract: the demo app is a minimal trusted built-in app that exercises package provisioning, worker-mode reconciliation, runner state sync, viewer rendering, input intent RPC, and failure isolation without using process, filesystem, key-value, ports, settings, or effects capabilities.

| Field | Value |
|---|---|
| Id | `dev.lattice.demo` |
| Kind | `demo` |
| Instance mode | `worker` |
| Runner | WASM |
| Viewer | WASM |

## State

The instance state stream is `/instances/<iid>/state` per [../app_sdk/11-instance-directory.md](../app_sdk/11-instance-directory.md), and this spec owns that stream family for `dev.lattice.demo` instances.

The root is a primitive `object` node of [../core/04-sync-state.md](../core/04-sync-state.md) with type name exactly `demo_state` and exactly two fields.

| Field | Type | Required | Meaning |
|---|---|---|---|
| `count` | number | required | Current demo counter |
| `note` | string | required | Last submitted note |

- DEMO-13: `hello` for a demo state stream carries `schema_version` 1.
- DEMO-14: Both fields are required, and `clear` of either is corruption per sync rules.
- DEMO-15: `count` is a finite integer-valued number, and negative values are valid because decrement has no floor.
- DEMO-16: A non-finite or non-integer `count` is corruption per [../core/04-sync-state.md](../core/04-sync-state.md) rules.
- DEMO-17: `note` is bounded by `DEMO_MAX_NOTE_BYTES` (code const); oversize state is a bound violation per sync rules.
- DEMO-1: Initial state is `count = 0` and `note = ""`.
- DEMO-2: Within one `latticed` lifetime, runner initialization may produce the DEMO-1 initial state only when no surviving committed instance-state stream exists for the instance; when committed instance state exists, recovery must reproduce the same canonical state bytes exactly per WH-4 of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md).
- DEMO-25: A `latticed` restart discards committed demo state in R6 per [../app_sdk/11-instance-recovery.md](../app_sdk/11-instance-recovery.md), and the runner starts again from the DEMO-1 initial state under a fresh stream incarnation.
- DEMO-3: A reset state must still produce a valid snapshot and normal sync resume; it must never corrupt the channel or replica.
- DEMO-4: The runner is the sole writer of demo state.
- DEMO-18: Malformed or out-of-schema state is corruption handled by sync desync rules, never by app-specific repair.
- DEMO-20: Per SP-116 of [../core/04-sync-state.md](../core/04-sync-state.md), the demo state schema registry maps schema version 1 to a validator enforcing exactly the type-name, field, `count`, and `note` rules of this spec.

## Intents

Method names follow [../app_sdk/13-platform-methods.md](../app_sdk/13-platform-methods.md).

| Wire method | Payload | Effect |
|---|---|---|
| `app.dev.lattice.demo.<iid>.increment` | zero bytes | increment `count` by 1 |
| `app.dev.lattice.demo.<iid>.decrement` | zero bytes | decrement `count` by 1 |
| `app.dev.lattice.demo.<iid>.reset` | zero bytes | reset `count` to 0 |
| `app.dev.lattice.demo.<iid>.set_note` | canonical postcard string `text` | set `note` to the submitted text |

- DEMO-23: In the method table `<iid>` is the exact ID-25 encoding of the target instance.
- DEMO-24: The viewer and runner see only the final action segments `increment`, `decrement`, `reset`, and `set_note`.
- DEMO-21: The request payloads of `increment`, `decrement`, and `reset` are exactly zero bytes, and the request payload of `set_note` is exactly the canonical postcard encoding of string `text` per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- DEMO-22: All four intent methods respond with the uniform `IntentResult` payload of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md).
- DEMO-5: The viewer emits actions and never mutates shared state locally.
- DEMO-6: The runner applies valid intents in worker arbitration order.
- DEMO-7: Transport malformedness outside the guest boundary, such as a malformed stream header, an overlength frame, or a mid-frame finish per [../core/03-rpc.md](../core/03-rpc.md), resets the call stream, never reaches the guest, and does not change state.
- DEMO-19: Every payload within `MAX_INTENT_BYTES` that does not match the exact per-method schema of DEMO-21 — nonzero payload bytes for `increment`, `decrement`, or `reset`; a payload decoding to the wrong postcard type; a payload with trailing or otherwise noncanonical bytes per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md); or a decoded `set_note` text exceeding `DEMO_MAX_NOTE_BYTES` — is app-level invalid inside the guest boundary, so the runner `intent` export returns a guest error and the host maps it to `IntentResult::error` on the healthy one-shot stream per WH-14 of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md) with no state change.

## Viewer

- DEMO-8: The main surface shows the current count, current note, increment and decrement buttons, a reset button, and a one-line note input.
- DEMO-9: The demo uses only the app guest SDK for the WIT boundary of [../app_sdk/15-wasm-runtime-wit.md](../app_sdk/15-wasm-runtime-wit.md) plus public view-tree, input-event, and synchronized state-node contracts of [../core/04-sync-state.md](../core/04-sync-state.md).
- DEMO-10: Loading, offline, failed, and empty states come from platform and product UI contracts rather than app-specific hidden state.

## Capability boundary

- DEMO-11: The app declares no process, filesystem, key-value, ports, settings, or effects capabilities in the PoC package.
- DEMO-12: The package is built in and trusted; it is not a third-party installation path.
