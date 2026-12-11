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

The root is a primitive `object` node of [../core/04-sync-state.md](../core/04-sync-state.md) with exactly two fields.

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
- DEMO-2: Demo state is ephemeral in the PoC and may reset when the worker-side runner or `latticed` restarts.
- DEMO-3: A reset state must still produce a valid snapshot and normal sync resume; it must never corrupt the channel or replica.
- DEMO-4: The runner is the sole writer of demo state.
- DEMO-18: Malformed or out-of-schema state is corruption handled by sync desync rules, never by app-specific repair.

## Intents

Method names follow [../app_sdk/13-platform-methods.md](../app_sdk/13-platform-methods.md).

| Method | Payload | Effect |
|---|---|---|
| `app.dev.lattice.demo.increment` | empty | increment `count` by 1 |
| `app.dev.lattice.demo.decrement` | empty | decrement `count` by 1 |
| `app.dev.lattice.demo.reset` | empty | reset `count` to 0 |
| `app.dev.lattice.demo.set_note` | `text` | set `note` to the submitted text |

- DEMO-5: The viewer sends intents as RPC calls and never mutates shared state locally.
- DEMO-6: The runner applies valid intents in worker arbitration order.
- DEMO-7: A malformed intent resets the call stream per RPC rules and does not change state.
- DEMO-19: A `set_note` text exceeding `DEMO_MAX_NOTE_BYTES` is malformed and handled by DEMO-7.

## Viewer

- DEMO-8: The main surface shows the current count, current note, increment and decrement buttons, a reset button, and a one-line note input.
- DEMO-9: The viewer uses only public view-tree and input contracts.
- DEMO-10: Loading, offline, failed, and empty states come from platform and product UI contracts rather than app-specific hidden state.

## Capability boundary

- DEMO-11: The app declares no process, filesystem, key-value, ports, settings, or effects capabilities in the PoC package.
- DEMO-12: The package is built in and trusted; it is not a third-party installation path.
