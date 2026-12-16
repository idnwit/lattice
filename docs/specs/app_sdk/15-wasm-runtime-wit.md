# WASM runtime WIT interface
Status: draft
Owns: the exact WIT text of the `lattice:app@1.0.0` and `lattice:app@1.1.0` `viewer` and `runner` worlds and the byte and count bounds of values crossing the ABI.
Abstract: this child of [15-wasm-runtime.md](15-wasm-runtime.md) pins the `lattice:app@1.0.0` WIT snapshot byte-for-byte and defines the additive `lattice:app@1.1.0` capability worlds. The additive `lattice:app@1.2.0` `fs-host` declarations live in [15-wasm-runtime-wit-1-2.md](15-wasm-runtime-wit-1-2.md), and the 1.3.0 async world and capability interfaces live in [15-wasm-runtime-wit-1-3.md](15-wasm-runtime-wit-1-3.md). Package identity, version acceptance, lifecycle, sandbox, and failure semantics stay in the parent. Tree and event encodings follow [01-view-tree-encoding.md](01-view-tree-encoding.md) and [02-input-events.md](02-input-events.md).
## WIT text 1.0.0
- WA-1: The v1.0.0 worlds are exactly this WIT text:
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
- WA-2: In 1.0.0 no capability import exists, the worlds import no WASI interface or host function, and a component declaring any runtime import fails to instantiate; type-only interface imports produced by WIT `use` carry no runtime authority and are permitted.
- WA-3: This text is the frozen `lattice:app@1.0.0` snapshot and every export of the module's targeted world is required.
## WIT additions 1.1.0
- WA-18: The `lattice:app@1.1.0` package is the 1.0.0 WIT text with the package version changed to `1.1.0`, the exact declarations below added inside `interface types`, the new interfaces, and the stated additions to each 1.0.0 world.
- WA-24: The `query-host.query` host call and runner `query` export carry only the final action segment of a manifest-declared query, and `query-result` carries the matching response bytes or none when the call failed or reset.
```wit
// added inside the existing interface types:
record proc-ref { proc: u64, epoch: u64 }
record size { cols: u16, rows: u16 }
record proc-output { proc: proc-ref, bytes: list<u8> }
record proc-exit { proc: proc-ref, status: exit-status }
record proc-resize { proc: proc-ref, size: size }
enum signal { hup, int, term, kill, quit, usr1, usr2, cont, stop }
variant exit-status { code(s32), signal(s32) }
variant proc-event {
    output(proc-output),
    exit(proc-exit),
    resize(proc-resize),
    gap,
}
enum proc-error {
    no-grant, unknown-template, invalid-template, unknown-proc,
    stale-epoch, size-out-of-range, write-too-large, input-full,
    spawn-failed, limit-reached, closing, process-gone,
}
interface process-host {
    use types.{proc-ref, size, signal as signal-kind, proc-error};
    spawn: func(template: string, size: size) -> result<proc-ref, proc-error>;
    write: func(proc: proc-ref, bytes: list<u8>) -> result<_, proc-error>;
    resize: func(proc: proc-ref, size: size) -> result<_, proc-error>;
    signal: func(proc: proc-ref, signal: signal-kind) -> result<_, proc-error>;
    finish: func() -> result<_, proc-error>;
}
interface settings-host {
    settings-snapshot: func() -> list<u8>;
}
interface effects-host {
    effect: func(method: string, payload: list<u8>) -> result<_, string>;
}
interface query-host { query: func(method: string, payload: list<u8>) -> result<_, string>; }
// added inside world viewer:
import settings-host;
import effects-host;
import query-host;
export settings-changed: func() -> result<_, string>;
export query-result: func(method: string, response: option<list<u8>>) -> result<_, string>;
// added inside world runner:
use types.{proc-event};
import process-host;
export state-delta: func() -> list<u8>;
export process-event: func(event: proc-event) -> result<_, string>;
export query: func(method: string, payload: list<u8>) -> result<list<u8>, string>;
```
- WA-19: The 1.1.0 `types` and worlds are additive over 1.0.0, and the full 1.1.0 package uses exactly the declarations above.
- WA-20: WIT orders of enum `signal`, variant `exit-status`, and enum `proc-error` match the canonical indices of [03-process.md](03-process.md), and `proc-event` order is `output`, `exit`, `resize`, `gap` per PR-40.
- WA-21: A component with a `>=1.1.0` api requires its world's new exports (`state-delta`, `process-event`, `query`, `settings-changed`, or `query-result`); the host ignores unknown newer exports within the accepted major version.
- WA-22: A 1.1.0 component may import only granted `process-host`, `settings-host`, `effects-host`, and `query-host`; any WASI or other runtime import fails instantiation per [15-wasm-runtime.md](15-wasm-runtime.md) WR-19 and WA-2.
- WA-12: An export first introduced in minor version `1.1.0` is required only in components declaring `1.1.0` or newer within major version 1, and a host ignores unknown newer exports within the accepted major version.
## Typed and opaque boundary
- WA-4: Platform-interpreted values, including action segments, render records, process records, and 1.3.0 capability records, resources, and results, are typed WIT.
- WA-10: `Action.method` and runner `intent(method)` carry only the final `<action>` segment defined by PM-7 of [13-platform-methods.md](13-platform-methods.md).
- WA-13: Neither guest-facing method string carries the application id, instance id, or full wire method.
- WA-14: A runner returns a guest error for a well-formed action its owning app spec does not define.
- WA-5: App-owned values, including state, intent, parameters, events, trees, action payloads, delta batches, settings snapshots, effect payloads, and query bytes, cross the ABI as `list<u8>` opaque bytes.
- WA-17: In schema/ABI v1 `init` receives exactly zero parameter bytes because non-empty create parameters are undefined.
- WA-6: The render-environment record is the WIT representation of `RenderEnv` from [10-focus-composition.md](10-focus-composition.md), with instance and project references using valid ID-25 identifier encodings of [11-instance-directory.md](11-instance-directory.md) when present.
- WA-23: Process output bytes inside one `proc-output` fit `PROC_OUTPUT_CHUNK_MAX_BYTES`, encoded `proc-event` values fit `MAX_PROCESS_EVENT_BYTES` of [03-process.md](03-process.md), `write` and query request bytes fit `MAX_INTENT_BYTES`, query response bytes fit `MAX_QUERY_RESPONSE_BYTES`, `effect` payloads fit `MAX_EFFECT_PAYLOAD_BYTES` of [08-effects.md](08-effects.md), settings snapshots fit `MAX_SETTINGS_SNAPSHOT_BYTES` of [07-settings.md](07-settings.md), and `state-delta` fit `MAX_SNAPSHOT_BYTES` of [../core/04-sync-resume.md](../core/04-sync-resume.md).
## Constants
| Constant | Meaning | Value |
|---|---|---|
| `MAX_STATE_BYTES` | largest state byte sequence in `load` or `state` | code const |
| `MAX_INTENT_BYTES` | largest intent or action payload byte sequence | code const |
| `MAX_PARAMS_BYTES` | largest create-parameter byte sequence in `init` | code const |
| `MAX_METHOD_BYTES` | largest guest-facing action segment in `intent` or `action` | code const |
| `MAX_ERROR_BYTES` | largest error string in a result | code const |
| `MAX_ACTIONS` | largest action list returned by one `handle` call | code const |
| `MAX_QUERY_RESPONSE_BYTES` | largest app query response payload, fitting one `MAX_FRAME_LEN` frame | code const |
| `ENVELOPE_HEADROOM_BYTES` | postcard envelope headroom of the WH-10 root-set op batch | 64 bytes |
- WA-7: `MAX_INTENT_BYTES`, `MAX_PARAMS_BYTES`, `MAX_METHOD_BYTES`, and `MAX_ERROR_BYTES` each fit with their carrying envelope inside one `MAX_FRAME_LEN` frame of [../core/03-rpc.md](../core/03-rpc.md).
- WA-8: `MAX_STATE_BYTES + ENVELOPE_HEADROOM_BYTES <= MAX_SNAPSHOT_BYTES` of [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WA-15: `ENVELOPE_HEADROOM_BYTES` is an upper bound for the postcard op-and-batch envelope of the WH-10 root replacement.
- WA-16: `MAX_SNAPSHOT_BYTES` already reserves the `SyncMessage` envelope inside `MAX_FRAME_LEN` per [../core/04-sync-resume.md](../core/04-sync-resume.md).
- WA-9: The encoded view tree is bounded by `MAX_TREE_BYTES` of [01-view-tree-encoding.md](01-view-tree-encoding.md), and the encoded input event by `IE_MAX_EVENT_BYTES` of [02-input-events.md](02-input-events.md).
- WA-11: The host never passes an input exceeding its bound to a guest; malformed or oversized non-render guest outputs are `invalid-encoding`, while bytes returned by `render` follow the VE-29 gate of [01-view-tree-encoding.md](01-view-tree-encoding.md).
