# Platform RPC methods

Status: draft
Owns: the namespace registry for inter-node RPC methods exposed by platform capabilities.
Composes [../core/03-rpc.md](../core/03-rpc.md); it does not redefine stream, framing, close, or cancellation semantics.

Abstract: platform RPC methods use typed, namespaced method names. This file allocates first-segment namespaces; the owning capability spec defines each method's payload, response, errors, and permission rules.

## Namespace rules

- PM-1: A method name is lowercase ASCII segments separated by dots, with the first segment allocated only by this registry.
- PM-2: A method name must not encode secrets, raw user input, or unbounded data; such data belongs in the framed payload.
- PM-3: The owning capability spec defines the exact method name, payload type, response type, and application errors for every method in its namespace.
- PM-4: Test methods live only under `test`; their conformance contract and test-only mode are owned by [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md).
- PM-5: App-specific intent methods use the namespace allocated by their owning app specification rather than a generic catch-all method when the platform needs routing or inspection.
- PM-6: A namespace row does not make a method available; availability begins only when the owning spec defines the method contract.
- PM-7: App-specific intent methods use `app.<app id>.<action>` so platform namespaces and app ids cannot collide.

## Registry

| Namespace | Owning contract | Purpose |
|---|---|---|
| `test` | [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md) | protocol conformance methods |
| `instance` | [00-instance-modes.md](00-instance-modes.md) | app instance lifecycle and activation |
| `process` | [03-process.md](03-process.md) | process spawn, input, resize, signal, and lifecycle control |
| `fs` | [04-fs.md](04-fs.md) | project filesystem methods |
| `kv` | [05-kv.md](05-kv.md) | key-value storage methods |
| `ports` | [06-ports.md](06-ports.md) | port declaration, detection, and forwarding control |
| `settings` | [07-settings.md](07-settings.md) | settings read and write methods |
| `pkg` | [12-package-provisioning.md](12-package-provisioning.md) | package inventory, transfer, cache, and selection |
| `workspace` | [14-workspace.md](14-workspace.md) | workspace, session, tab, pane, and placement actions |
| `app` | owning app specs | app-specific intent methods |

## Open questions

- TBD: does node operational control need a separate non-app `node` namespace, or is it local CLI functionality rather than inter-node RPC?
