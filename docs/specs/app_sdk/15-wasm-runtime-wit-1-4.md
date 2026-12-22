# WASM runtime WIT 1.4.0 additions

Status: draft
Owns: the additive `lattice:app@1.4.0` WIT world declarations, `fs-usage` record, `statvfs` filesystem call, `timer-host` interface, and runner `tick` export.

Abstract: this child of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md) defines the additive 1.4.0 WIT declarations over [15-wasm-runtime-wit-1-3.md](15-wasm-runtime-wit-1-3.md). The 1.0.0 through 1.3.0 WIT snapshots stay byte-for-byte unchanged. [04-fs-async.md](04-fs-async.md) owns `statvfs` behavior, [04-timer.md](04-timer.md) owns `timer-host` behavior, and [15-wasm-runtime-async.md](15-wasm-runtime-async.md) owns `tick` execution rules.

## WIT additions 1.4.0

- WA-47: The `lattice:app@1.4.0` package is the 1.3.0 WIT text with the package version changed to `1.4.0`, `fs-usage` and `timer-error` added inside `interface types`, `statvfs` added inside `interface fs-async-host`, `interface timer-host` added, and world `runner` extended as shown.
- WA-48: The 1.0.0 through 1.3.0 WIT snapshots stay byte-for-byte unchanged so existing package identifiers never change.

```wit
// inside the existing interface types, add:
record fs-usage { total: u64, used: u64 }
enum timer-error { denied, invalid-duration, limit-reached }

// inside the existing interface fs-async-host, extend its types use list and add:
statvfs: async func(path: string) -> result<fs-usage, fs-error>;

interface timer-host {
    use types.{timer-error};
    sleep: async func(duration-ms: u64) -> result<_, timer-error>;
    now-monotonic-ms: func() -> u64;
    now-wall-ms: func() -> u64;
}

world runner {
    use types.{proc-event};
    import process-host;
    import fs-async-host;
    import net-host;
    import timer-host;
    export init: async func(params: list<u8>) -> result<_, string>;
    export load: async func(state: list<u8>) -> result<_, string>;
    export intent: async func(method: string, payload: list<u8>) -> result<_, string>;
    export tick: async func() -> result<_, string>;
    export state: async func() -> list<u8>;
    export state-delta: async func() -> list<u8>;
    export process-event: async func(event: proc-event) -> result<_, string>;
    export query: async func(method: string, payload: list<u8>) -> result<list<u8>, string>;
}
```

- WA-49: World `viewer` keeps the 1.3.0 declarations and exports with its interfaces carrying the `1.4.0` package version.
- WA-50: `timer-host` is runner-only, and a viewer importing `timer-host` fails instantiation per WR-19 and WR-74.
- WA-51: WIT order of `timer-error` is `denied`, `invalid-duration`, `limit-reached`.
- WA-52: Export `tick` is an async-lifted function invoked by the host for periodic wakeups when the manifest configures `tick_interval_ms`.
- WA-53: Export `tick` runs serialized with every other export per WR-75 in stage `tick` with manifest-granted capability access.
- WA-54: A 1.4.0 component importing WASI, an unknown interface, or a capability interface its manifest does not grant fails instantiation fail-closed.
- WA-55: A 1.4.0 runner without a `timer` manifest grant still fails instantiation if it imports `timer-host`.
- WA-56: A 1.4.0 viewer compiles through the 1.4.0 package-version path on the async-capable engine and routes independently from 1.3.0 viewers.
- WA-57: WIT order of `fs-usage` is `total`, `used`, and `statvfs` is the final `fs-async-host` function in the 1.4.0 package.
- WA-58: The 1.4.0 `statvfs` import requires the manifest `fs` `statvfs` grant of PERM-17 of [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md).

## Open questions
- TBD: should a later 1.x version pass a structured tick context (sequence number and monotonic timestamp) to `tick`?
