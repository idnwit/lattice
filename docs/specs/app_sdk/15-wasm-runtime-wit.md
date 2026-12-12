# WASM runtime WIT interface

Status: draft
Owns: the exact WIT text of the `lattice:app@1.0.0` `viewer` and `runner` worlds and the byte and count bounds of values crossing the ABI.

Abstract: this child of [15-wasm-runtime.md](15-wasm-runtime.md) pins the `lattice:app@1.0.0` WIT snapshot byte-for-byte so independent host and guest toolchains implement the same contract. Package identity, version acceptance, lifecycle, sandbox, and failure semantics stay in the parent. Tree and event encodings follow [01-view-tree-encoding.md](01-view-tree-encoding.md) and [02-input-events.md](02-input-events.md).

## WIT text

- WA-1: The v1 worlds are exactly this WIT text:

```wit
package lattice:app@1.0.0;

interface types {
    record render-env {
        instance: string,
        project: option<string>,
        focused-instance: option<string>,
        focused-project: option<string>,
    }
    record action {
        method: string,
        payload: list<u8>,
    }
}

world viewer {
    use types.{render-env, action};
    export load: func(state: list<u8>) -> result<_, string>;
    export render: func(env: render-env) -> list<u8>;
    export handle: func(event: list<u8>) -> result<list<action>, string>;
}

world runner {
    export init: func(params: list<u8>) -> result<_, string>;
    export load: func(state: list<u8>) -> result<_, string>;
    export intent: func(method: string, payload: list<u8>) -> result<_, string>;
    export state: func() -> list<u8>;
}
```

- WA-2: No capability import exists in v1, v1 worlds import no WASI interface or host function, and a component declaring any runtime import fails to instantiate; type-only interface imports produced by WIT `use` carry no runtime authority and are permitted.
- WA-3: This text is the `lattice:app@1.0.0` snapshot, and every export of the module's targeted world is required.
- WA-12: An export first introduced in minor version `1.x` is required only in components declaring package version `1.x` or newer within major version 1, is never required in a component declaring exactly `1.0.0`, and a host ignores unknown newer exports within the accepted major version per the acceptance rules of [15-wasm-runtime.md](15-wasm-runtime.md).

## Typed and opaque boundary

- WA-4: Platform-interpreted values — action segments and the render-environment record — are typed WIT, never opaque bytes.
- WA-10: `Action.method` and runner `intent(method)` carry only the final `<action>` segment defined by PM-7 of [13-platform-methods.md](13-platform-methods.md).
- WA-13: Neither guest-facing method string carries the application id, instance id, or full wire method.
- WA-14: A runner returns a guest error for a well-formed action its owning app spec does not define.
- WA-5: App-schema values — state, intent, parameters, events, trees, and action payloads — cross the ABI as `list<u8>` opaque bytes per [15-wasm-runtime.md](15-wasm-runtime.md).
- WA-17: In schema/ABI v1 `init` receives exactly zero parameter bytes because non-empty create parameters are undefined.
- WA-6: The render-environment record is the WIT representation of `RenderEnv` from [10-focus-composition.md](10-focus-composition.md), with instance and project references using valid ID-25 identifier encodings of [11-instance-directory.md](11-instance-directory.md) when present.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STATE_BYTES` | largest state byte sequence in `load` or `state` | code const |
| `MAX_INTENT_BYTES` | largest intent or action payload byte sequence | code const |
| `MAX_PARAMS_BYTES` | largest create-parameter byte sequence in `init` | code const |
| `MAX_METHOD_BYTES` | largest guest-facing action segment in `intent` or `action` | code const |
| `MAX_ERROR_BYTES` | largest error string in a result | code const |
| `MAX_ACTIONS` | largest action list returned by one `handle` call | code const |
| `ENVELOPE_HEADROOM_BYTES` | postcard envelope headroom of the WH-10 root-set op batch | 64 bytes |

- WA-7: `MAX_INTENT_BYTES`, `MAX_PARAMS_BYTES`, `MAX_METHOD_BYTES`, and `MAX_ERROR_BYTES` each fit with their carrying envelope inside one `MAX_FRAME_LEN` frame of [../core/03-rpc.md](../core/03-rpc.md).
- WA-8: `MAX_STATE_BYTES + ENVELOPE_HEADROOM_BYTES <= MAX_SNAPSHOT_BYTES` of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WA-15: `ENVELOPE_HEADROOM_BYTES` is an upper bound for the postcard op-and-batch envelope of the WH-10 root replacement.
- WA-16: `MAX_SNAPSHOT_BYTES` already reserves the `SyncMessage` envelope inside `MAX_FRAME_LEN` per [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WA-9: The encoded view tree is bounded by `MAX_TREE_BYTES` of [01-view-tree-encoding.md](01-view-tree-encoding.md), and the encoded input event by `IE_MAX_EVENT_BYTES` of [02-input-events.md](02-input-events.md).
- WA-11: The host never passes an input exceeding its bound to a guest; malformed or oversized non-render guest outputs are `invalid-encoding`, while bytes returned by `render` follow the VE-29 gate of [01-view-tree-encoding.md](01-view-tree-encoding.md).
