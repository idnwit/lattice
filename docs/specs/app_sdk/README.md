# App SDK

Status: draft
Owns: the boundary between the Lattice platform and app authors.

Abstract: the app SDK is the set of capability contracts app code uses. One flat file per capability domain — each covers both the runner side (on the worker) and the viewer side (on the deck) of its concern. v1 ships built-in trusted apps only, so no permission machinery exists here.

```text
app crate
├─ runner on worker ──┐
└─ viewer on deck ────┴──▶ app_sdk capability contracts
```

1. Core specs own transport, sync, and identity; this layer owns only contracts exposed to app code.
2. Runner state syncs to viewers per [../core/04-sync-protocol.md](../core/04-sync-protocol.md); viewer intent travels as rpc per [../core/03-rpc.md](../core/03-rpc.md).
3. Built-in apps compose these contracts; they do not define new platform primitives.
4. Implementation mechanics stay in [../../architecture/](../../architecture/).

## Contracts

| Document | App-facing subject |
|---|---|
| [04-fs.md](04-fs.md) | Project identity, root binding, file methods, paths, `FileRef` |
| [03-process.md](03-process.md) | Spawn templates, process lifecycle, instance termination |
| [05-kv.md](05-kv.md) | Key-value storage: worker-durable and deck-local scopes |
| [06-ports.md](06-ports.md) | Declared ports, detected listeners, forwards, deck listeners |
| [08-settings.md](08-settings.md) | App-declared settings, scopes, control types, error codes |
| [07-secrets.md](07-secrets.md) | Per-instance generated secrets and spawn substitution |
| [01-view-tree.md](01-view-tree.md) | Viewer rendering contract and host-rendered views |
| [02-input-events.md](02-input-events.md) | Input event kinds, delivery, viewer responses |
| [09-clipboard.md](09-clipboard.md) | Clipboard access on the viewing deck |
| [10-notify.md](10-notify.md) | System notifications on the viewing deck |
| [11-ide.md](11-ide.md) | Opening project paths in an IDE on the viewing deck |

## Dependency rules

1. Every contract here composes `../core/` specs only.
2. No contract may restate core protocol rules; it links them.
3. Apps and product UI reference these contracts; they never redefine them.

## Open questions

- TBD: how are third-party store apps sandboxed and permissioned?
