# App SDK

Status: draft
Owns: the boundary between the Lattice platform and app authors.

Abstract: the app SDK is the set of capability contracts app code uses. One file covers one capability contract, with child files when the budget forces a split. Every host capability requires an explicit manifest declaration; v1 ships built-in trusted apps only.

```text
app crate
├─ runner on worker ──┐
└─ viewer on deck ────┴──▶ app_sdk capability contracts
```

1. Core specs own transport, sync, and identity; this layer owns only contracts exposed to app code.
2. Runner state syncs to viewers per [../core/04-sync-protocol.md](../core/04-sync-protocol.md); viewer intent travels as rpc per [../core/03-rpc.md](../core/03-rpc.md).
3. Built-in apps compose these contracts; they do not define new platform primitives.
4. Implementation mechanics stay in [../../architecture/](../../architecture/) (historical pre-greenfield design reference; the specs here are normative).

## Contracts

| Document | App-facing subject |
|---|---|
| [00-instance-modes.md](00-instance-modes.md) | Pane, project, and worker instance activation, cardinality, binding, lifecycle |
| [00-instance-rpc.md](00-instance-rpc.md) | Exact `instance` RPC payloads, responses, and errors |
| [01-view-tree.md](01-view-tree.md) | Viewer rendering contract and host-rendered views |
| [01-view-tree-encoding.md](01-view-tree-encoding.md) | Serialized view-tree schema, validation, versioning, reconciliation |
| [01-view-tree-v1.md](01-view-tree-v1.md) | Vocabulary v1 widgets, cell model, terminal and host-view semantics |
| [01-view-tree-surfaces.md](01-view-tree-surfaces.md) | UI surface registry and tree partition |
| [02-input-events.md](02-input-events.md) | Input event kinds, delivery, viewer responses |
| [02-input-events-v1.md](02-input-events-v1.md) | Appended input v1 events, resize, delivery bounds |
| [03-process.md](03-process.md) | Process types, spawn templates, host operations, lifecycle, journal recovery |
| [04-fs.md](04-fs.md) | Project root binding, file methods, paths, `FileRef` |
| [04-fs-async.md](04-fs-async.md) | 1.3.0 async `fs` handles, streaming, metadata, atomic writes, errors |
| [04-net.md](04-net.md) | 1.3.0 outbound TCP `net` capability, targets, DNS policy, errors |
| [04-timer.md](04-timer.md) | 1.4.0 async `timer` capability, clocks, guest timing primitives, bounds, errors |
| [04-fs-roots.md](04-fs-roots.md) | Worker root set confining project folders |
| [05-app-state.md](05-app-state.md) | App-state directory scope under `fs`: worker, project, and pane isolation |
| [06-ports.md](06-ports.md) | Declared ports, detected listeners, forwards, deck listeners |
| [07-settings.md](07-settings.md) | App-declared settings, canonical records, resolution, viewer delivery |
| [08-effects.md](08-effects.md) | Viewer-invoked deck-local effects: clipboard, notify, open, host-call envelope |
| [09-extensions.md](09-extensions.md) | Deck-chrome extension fragment shapes and manifest contributions |
| [10-focus-composition.md](10-focus-composition.md) | Device-local render environment and focus-based extension visibility |
| [11-instance-directory.md](11-instance-directory.md) | Worker instance metadata stream and extension-only viewer discovery |
| [11-instance-recovery.md](11-instance-recovery.md) | Instance restart ids, durable creation facts, and R6 state reset |
| [12-package-provisioning.md](12-package-provisioning.md) | Built-in package identity, canonical bytes, transfer, worker cache, version selection |
| [12-package-viewer.md](12-package-viewer.md) | Deck viewer resolution, fetch by hash, and deck cache |
| [12-package-manifest.md](12-package-manifest.md) | v1 manifest fields and fail-closed validation |
| [12-package-manifest-1-3.md](12-package-manifest-1-3.md) | 1.3.0 capability resource records, TOML syntax, canonical layout |
| [12-package-manifest-1-4.md](12-package-manifest-1-4.md) | 1.4.0 `timer` capability syntax, `tick_interval_ms`, canonical layout |
| [12-package-rpc.md](12-package-rpc.md) | Exact `pkg` RPC payloads, errors, and package byte bound |
| [13-platform-methods.md](13-platform-methods.md) | Namespace registry for platform RPC methods |
| [14-project.md](14-project.md) | Worker-owned project records, project ids, `/projects` stream |
| [14-project-rpc.md](14-project-rpc.md) | Exact `project` RPC payloads, responses, and errors |
| [14-workspace.md](14-workspace.md) | Worker-owned workspace, session, tab, and pane-placement state |
| [14-workspace-rpc.md](14-workspace-rpc.md) | Exact workspace RPC payloads, responses, and errors |
| [14-workspace-store.md](14-workspace-store.md) | Durable `/workspace` storage and restart recovery |
| [15-wasm-runtime.md](15-wasm-runtime.md) | WASM ABI contract: versioned worlds, export lifecycle, encoding boundary, sandbox, failure classes |
| [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md) | Exact 1.0.0 and 1.1.0 WIT worlds and ABI byte/count bounds |
| [15-wasm-runtime-wit-1-2.md](15-wasm-runtime-wit-1-2.md) | Additive 1.2.0 runner `fs-host` WIT declarations and bounds |
| [15-wasm-runtime-wit-1-3.md](15-wasm-runtime-wit-1-3.md) | Additive 1.3.0 async runner world and typed `fs`/`net` WIT |
| [15-wasm-runtime-wit-1-4.md](15-wasm-runtime-wit-1-4.md) | Additive 1.4.0 `timer-host` interface and runner `tick` export |
| [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md) | Capability resources, levels, access modes, permission wrapper |
| [15-wasm-runtime-spawn.md](15-wasm-runtime-spawn.md) | Guest task spawn, `JoinHandle`, lifetime, cancellation and join |
| [15-wasm-runtime-async.md](15-wasm-runtime-async.md) | 1.3.0 async runner invocation, stages, limits, cancellation |
| [15-wasm-runtime-host-async.md](15-wasm-runtime-host-async.md) | 1.3.0 async runner transactions, state, query discard, failures |
| [15-wasm-runtime-host.md](15-wasm-runtime-host.md) | Host mediation of runner state into sync commits and uniform intent RPC responses |
| [15-wasm-runtime-intent-stream.md](15-wasm-runtime-intent-stream.md) | Ordered intent channel, deck and worker bounds, connection loss |
| [16-metrics.md](16-metrics.md) | Worker metric set, sampling, retention, gaps, staleness, `/metrics` stream |
| [16-metrics-encoding.md](16-metrics-encoding.md) | `metrics_history` domain encoding, patch, validation, byte budget |

## Availability

- Version `lattice:app@1.0.0` exposes no capability import per WR-20 of [15-wasm-runtime.md](15-wasm-runtime.md) and WA-2 of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md), so frozen 1.0.0 packages keep their exact bytes and behavior.
- Version `lattice:app@1.1.0` additively exposes process host calls to granted built-in runners and settings/effects host calls to granted built-in viewers per WR-61 and WR-68 of [15-wasm-runtime.md](15-wasm-runtime.md); ungranted imports still fail instantiation.
- Version `lattice:app@1.2.0` additively adds the runner-only read-only `fs-host` import under manifest-declared `fs-read` resources per WR-72 of [15-wasm-runtime.md](15-wasm-runtime.md).
- Version `lattice:app@1.3.0` adds async-lifted runner exports and typed async `fs-async-host` and `net-host` imports under structured manifest resources per [15-wasm-runtime-wit-1-3.md](15-wasm-runtime-wit-1-3.md) and [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md).
- Version `lattice:app@1.4.0` additively adds `timer-host`, the periodic runner `tick` export, and `fs-async-host.statvfs` per [15-wasm-runtime-wit-1-4.md](15-wasm-runtime-wit-1-4.md), [04-timer.md](04-timer.md), and [04-fs-async.md](04-fs-async.md).
- Ports, 1.4.0 `effects-host` declarations, and `app-state` fs scopes remain future contracts until an exact transport and version exists for them.

## Dependency rules

1. Every contract composes `../core/` specs rather than redefining them.
2. Cross-references inside `app_sdk/` navigate ownership; they never copy rules.
3. Apps and product UI reference these contracts; they never redefine them.

## Open questions

- TBD: how are third-party store apps sandboxed and permissioned?
