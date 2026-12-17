# WASM runtime WIT 1.3.0 additions

Status: draft
Owns: the additive `lattice:app@1.3.0` async runner world, typed `fs` and `net` capability interfaces, and their ABI bounds.

Abstract: this child of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md) defines the additive 1.3.0 WIT declarations over 1.2.0. The 1.0.0, 1.1.0, and 1.2.0 snapshots stay byte-for-byte unchanged. [04-fs-async.md](04-fs-async.md), [04-net.md](04-net.md), and [15-wasm-runtime-async.md](15-wasm-runtime-async.md) own capability behavior.

## WIT additions 1.3.0
- WA-33: The `lattice:app@1.3.0` package is the 1.2.0 WIT text with the package version changed to `1.3.0`, `fs-error` extended, the declarations below added inside `interface types`, the new interfaces below, and world `runner` changed as shown.
- WA-34: The 1.2.0 `fs-host` interface stays declared in the 1.3.0 package, and world `runner` no longer imports it.
- WA-35: The 1.3.0 package keeps every 1.2.0 interface and type declaration and changes only the shown runner imports and async exports, so 1.0.0 through 1.2.0 package identifiers never change.
```wit
// inside the existing interface types, extend fs-error and add:
enum fs-error { not-found, denied, too-large, io, exists, changed, not-empty }
enum open-mode { read, write, read-write }
enum seek-whence { start, current, end }
enum remove-mode { trash, permanent }
enum net-error { denied, invalid-target, dns, connect-failed, closed, too-large, io }
interface fs-async-host {
    use types.{entry, dir-listing, fs-error, open-mode, seek-whence, remove-mode};
    resource file {
        read: async func(max-bytes: u64) -> result<list<u8>, fs-error>;
        write: async func(bytes: list<u8>) -> result<u64, fs-error>;
        seek: async func(offset: s64, whence: seek-whence) -> result<u64, fs-error>;
        stat: async func() -> result<entry, fs-error>;
    }
    open: async func(path: string, mode: open-mode) -> result<file, fs-error>;
    read-dir: async func(path: string) -> result<dir-listing, fs-error>;
    stat: async func(path: string) -> result<entry, fs-error>;
    mkdir: async func(path: string, parents: bool) -> result<_, fs-error>;
    rename: async func(from-path: string, to-path: string, overwrite: bool) -> result<_, fs-error>;
    remove: async func(path: string, mode: remove-mode, if-match: option<string>) -> result<_, fs-error>;
    write-file: async func(path: string, bytes: list<u8>, if-match: option<string>) -> result<string, fs-error>;
    read-text: async func(path: string) -> result<string, fs-error>;
}
interface net-host {
    use types.{net-error};
    resource tcp-stream {
        read: async func(max-bytes: u64) -> result<list<u8>, net-error>;
        write: async func(bytes: list<u8>) -> result<u64, net-error>;
        shutdown: async func() -> result<_, net-error>;
    }
    connect: async func(host: string, port: u16) -> result<tcp-stream, net-error>;
}
world runner {
    use types.{proc-event};
    import process-host;
    import fs-async-host;
    import net-host;
    export init: async func(params: list<u8>) -> result<_, string>;
    export load: async func(state: list<u8>) -> result<_, string>;
    export intent: async func(method: string, payload: list<u8>) -> result<_, string>;
    export state: async func() -> list<u8>;
    export state-delta: async func() -> list<u8>;
    export process-event: async func(event: proc-event) -> result<_, string>;
    export query: async func(method: string, payload: list<u8>) -> result<list<u8>, string>;
}
```
- WA-36: World `viewer` keeps the 1.2.0 declarations and exports, and its interfaces carry the 1.3.0 package version.
- WA-37: Every 1.3.0 `runner` export is an async-lifted function with the same parameter and result types as its 1.2.0 export.
- WA-38: `fs-async-host` and `net-host` are runner-only, and a viewer importing either fails instantiation per WR-19 and WR-74.
- WA-39: WIT order of `fs-error` is `not-found`, `denied`, `too-large`, `io`, `exists`, `changed`, `not-empty`.
- WA-40: WIT order of `open-mode` is `read`, `write`, `read-write`, `seek-whence` is `start`, `current`, `end`, and `remove-mode` is `trash`, `permanent`.
- WA-41: WIT order of `net-error` is `denied`, `invalid-target`, `dns`, `connect-failed`, `closed`, `too-large`, `io`.
- WA-42: Resource `file` and `tcp-stream` handles are instance-scoped opaque handles, and dropping a handle closes its resource.
- WA-43: Platform capability calls use typed WIT records and resources only, and no capability call carries opaque postcard bytes.
- WA-44: Every capability path string is bounded by `RELPATH_MAX_BYTES` for project paths and `CAPABILITY_TARGET_MAX_BYTES` for global paths; other bounds follow [04-fs-async.md](04-fs-async.md) and [04-net.md](04-net.md).
- WA-45: A 1.3.0 component importing WASI, an unknown interface, or a capability interface its manifest does not grant fails instantiation fail-closed.
- WA-46: A 1.3.0 viewer compiles through the 1.3.0 package-version path on the async-capable engine with manifest-derived viewer grants, and deck wiring routes 1.3.0 packages to it rather than to the 1.2.0 world.
