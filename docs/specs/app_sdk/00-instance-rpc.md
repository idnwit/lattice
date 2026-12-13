# Instance RPC

Status: draft
Owns: the exact canonical postcard request, response, and application-error schemas of the `instance` methods.

Abstract: this child of [00-instance-modes.md](00-instance-modes.md) defines the v1 explicit create and close intents for pane-mode instances. Mode semantics and lifecycle stay in the parent; framing and close semantics follow [../core/03-rpc.md](../core/03-rpc.md). Scoped instances have no create or close intent in v1 per IM-15 and IM-26.

```mermaid
sequenceDiagram
    participant D as deck
    participant W as worker
    D->>W: instance.create { app, project }
    W-->>D: ok(iid)
    W-->>D: /instances record appears
    D->>W: instance.close { iid }
    W-->>D: ok
    W-->>D: /instances record removed after close completes
```

## Method schemas

- IR-1: Request and response payloads encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- IR-2: Request records encode the fields in table order, normative byte-for-byte.
- IR-3: Both methods are one-shot calls from a deck to a worker per RPC-17 of [../core/03-rpc.md](../core/03-rpc.md).

| Method | Request record | `ok` payload |
|---|---|---|
| `instance.create` | `{ app: string, project: string }` | `string` containing the new `iid` |
| `instance.close` | `{ iid: string }` | unit, with no bytes after the variant tag |

- IR-4: `app` is an application id per MF-3 of [12-package-manifest.md](12-package-manifest.md).
- IR-5: The returned and requested `iid` use the encoding of ID-25 of [11-instance-directory.md](11-instance-directory.md).
- IR-6: `project` is required and names the project the new pane-mode instance binds per IM-8 of [00-instance-modes.md](00-instance-modes.md).
- IR-7: Every method response is a method-specific enum whose variant `0 = ok` carries the table's ok payload and whose variant `1 = error` carries `InstanceError`, normative byte-for-byte.
- IR-8: Method response enums are append-only, and existing variant indices never change or recycle.
- IR-9: A request that fails canonical postcard or type-shape decoding resets the call stream per [../core/03-rpc.md](../core/03-rpc.md) and never produces an `InstanceError` response.

## Errors

- IR-10: Enum `InstanceError` encodes with exactly these variants in this order, normative byte-for-byte and append-only — `0 = unknown_app`, `1 = unknown_instance`, `2 = not_pane_mode`, `3 = limit_reached`, `4 = unknown_project`.

| Variant | Rejection meaning |
|---|---|
| `unknown_app` | The worker has no selected package for `app` |
| `unknown_instance` | `iid` violates ID-25 or names no present `/instances` record; a close retried after removal returns it by design |
| `not_pane_mode` | `app` or the instance of `iid` uses a scoped mode |
| `limit_reached` | The directory already holds `IDIR_MAX_INSTANCES` records |
| `unknown_project` | `project` names no record in the worker's `/projects` stream of [14-project.md](14-project.md) |

## Semantics

- IR-11: `instance.create` starts one new pane-mode instance on the worker's selected package for `app`, per IM-6 of [00-instance-modes.md](00-instance-modes.md).
- IR-12: `instance.create` never creates a workspace placement, keeping creation separate from attachment as WSPC-13 of [14-workspace.md](14-workspace.md) does.
- IR-13: `instance.close` closes one pane-mode instance per PR-6 of [03-process.md](03-process.md).
- IR-14: `instance.close` on a scoped instance returns `not_pane_mode`, per IM-26 of [00-instance-modes.md](00-instance-modes.md).
- IR-15: `instance.create` is the only create intent v1 defines.
- IR-16: The `instance.close` `ok` response means the close is committed and the directory record shows phase `closing`.
- IR-17: Record removal per ID-5 of [11-instance-directory.md](11-instance-directory.md) follows the `ok` response once the close completes.
- IR-18: `instance.close` on an instance already in phase `closing` returns `ok`.
- IR-19: `instance.create` validates `project` against the worker's project set.

Tests that run before project records exist seed a fixture project in the worker's project set.

| Order | `instance.create` check | Outcome |
|---|---|---|
| 1 | Canonical postcard decode | Stream reset per IR-9 |
| 2 | `app` has a selected package | `unknown_app` |
| 3 | `app` uses pane mode | `not_pane_mode` |
| 4 | `project` is in the worker's project set | `unknown_project` |
| 5 | Directory below `IDIR_MAX_INSTANCES` | `limit_reached` |

- IR-20: `instance.create` evaluates the checks in ascending order and returns the first failure.
- IR-21: The worker's project set is the set of records in its `/projects` stream of [14-project.md](14-project.md).
- IR-22: A deck creating a pane-mode instance for a session passes that session's `project` as `project`.
- IR-23: Attach-time project matching is owned by WSPC-39 of [14-workspace.md](14-workspace.md).

## Open questions

- TBD: how does `instance.create` start a runner-less (`runner = "none"`) pane-mode package, which the runner host cannot run?
