# Platform RPC methods

Status: draft
Owns: the namespace registry for inter-node RPC methods exposed by platform capabilities.
Composes [../core/03-rpc.md](../core/03-rpc.md); it does not redefine stream, framing, close, or cancellation semantics.

Abstract: platform RPC methods use typed, namespaced method names. This file allocates first-segment namespaces; the owning capability spec defines each method's payload, response, errors, and permission rules.

## Namespace rules

- PM-1: A method name consists of dot-separated segments matching this shape.

| Part | Rule |
|---|---|
| Every segment's characters | Lowercase ASCII letters, digits, and `_` |
| Every segment's start | A letter or digit |
| First segment | Allocated only by this registry |

- PM-2: A method name must not encode secrets, raw user input, or unbounded data; such data belongs in the framed payload.
- PM-3: The owning capability spec defines the exact method name, payload type, response type, and application errors for every method in its namespace.
- PM-4: Test methods live only under `test`; their conformance contract and test-only mode are owned by [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md).
- PM-5: App-specific intent methods use the namespace allocated by their owning app specification rather than a generic catch-all method when the platform needs routing or inspection.
- PM-6: A namespace row does not make a method available; availability begins only when the owning spec defines the method contract.
- PM-7: An app intent wire method has the shape `app.<app-id>.<iid>.<action>`.

| Placeholder | Rule |
|---|---|
| `<app-id>` | One or more nonempty PM-1 segments |
| `<iid>` | Exactly one ID-25 encoding of [11-instance-directory.md](11-instance-directory.md) |
| `<action>` | One nonempty PM-1 segment |

- PM-8: Parsing is unambiguous because `<action>` is the final segment and `<iid>` is the penultimate segment.
- PM-9: A grammatically invalid app intent method, or one whose application id and `iid` do not resolve, is unserved and resets under RPC-26 of [../core/03-rpc.md](../core/03-rpc.md).
- PM-10: The full wire method `app.<app-id>.<iid>.<action>`, framed as the method string of the `StreamHeader::Call` header frame per RPC-14 and RPC-25 of [../core/03-rpc.md](../core/03-rpc.md), must fit within one `MAX_FRAME_LEN` frame of [../core/03-rpc.md](../core/03-rpc.md); an owning app spec whose wire method cannot meet this bound is invalid.
- PM-11: The `<action>` segment is bounded by `MAX_METHOD_BYTES` of [15-wasm-runtime-wit.md](15-wasm-runtime-wit.md), and the application id is bounded and owned by the owning app specification rather than this registry.

## Registry

| Namespace | Owning contract | Purpose |
|---|---|---|
| `test` | [../core/08-rpc-testkit.md](../core/08-rpc-testkit.md) | protocol conformance methods |
| `instance` | [00-instance-modes.md](00-instance-modes.md), [00-instance-rpc.md](00-instance-rpc.md) | app instance lifecycle and activation |
| `process` | [03-process.md](03-process.md) | process spawn, input, resize, signal, and lifecycle control |
| `fs` | [04-fs.md](04-fs.md) | project filesystem methods |
| `net` | [04-net.md](04-net.md) | outbound network capability namespace, no RPC methods defined in v1.3 |
| `ports` | [06-ports.md](06-ports.md) | port declaration, detection, and forwarding control |
| `settings` | [07-settings.md](07-settings.md) | settings read and write methods |
| `project` | [14-project.md](14-project.md), [14-project-rpc.md](14-project-rpc.md) | project record creation, rename, and removal |
| `pkg` | [12-package-provisioning.md](12-package-provisioning.md), [12-package-rpc.md](12-package-rpc.md) | package inventory, transfer, cache, and selection |
| `workspace` | [14-workspace.md](14-workspace.md), [14-workspace-rpc.md](14-workspace-rpc.md) | workspace, session, tab, pane, and placement actions |
| `app` | owning app specs | app-specific intent methods |

## Defined methods

- PM-12: This table indexes every defined platform method outside `test` and `app` together with its owning contract.

| Method | Owning contract |
|---|---|
| `instance.create` | [00-instance-rpc.md](00-instance-rpc.md) |
| `instance.close` | [00-instance-rpc.md](00-instance-rpc.md) |
| `pkg.inventory` | [12-package-rpc.md](12-package-rpc.md) |
| `pkg.get` | [12-package-rpc.md](12-package-rpc.md) |
| `project.create` | [14-project-rpc.md](14-project-rpc.md) |
| `project.rename` | [14-project-rpc.md](14-project-rpc.md) |
| `project.remove` | [14-project-rpc.md](14-project-rpc.md) |
| `workspace.session.create` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.session.rename` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.session.kill` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.tab.create` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.tab.rename` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.tab.close` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.tab.kill` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.placement.attach` | [14-workspace-rpc.md](14-workspace-rpc.md) |
| `workspace.placement.detach` | [14-workspace-rpc.md](14-workspace-rpc.md) |

## Open questions

- TBD: does node operational control need a separate non-app `node` namespace, or is it local CLI functionality rather than inter-node RPC?
