# Workspace RPC

Status: draft
Owns: the exact canonical postcard request, response, and application-error schemas of workspace methods.

Abstract: this child of [14-workspace.md](14-workspace.md) defines the byte-exact RPC payloads of the workspace namespace. Workspace state ownership and action semantics stay in the parent; framing and close semantics follow [../core/03-rpc.md](../core/03-rpc.md).

## Method schemas

- WSR-1: Request and response payloads encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- WSR-2: Request records encode the fields in table order, normative byte-for-byte.

| Method | Request record | `ok` payload |
|---|---|---|
| `workspace.session.create` | `{ project: string, title: string }` | `string` containing the session id |
| `workspace.session.rename` | `{ session: string, title: string }` | unit, with no bytes after the variant tag |
| `workspace.session.kill` | `{ session: string }` | unit, with no bytes after the variant tag |
| `workspace.tab.create` | `{ session: string, title: string }` | `string` containing the tab id |
| `workspace.tab.rename` | `{ tab: string, title: string }` | unit, with no bytes after the variant tag |
| `workspace.tab.close` | `{ tab: string }` | unit, with no bytes after the variant tag |
| `workspace.tab.kill` | `{ tab: string }` | unit, with no bytes after the variant tag |
| `workspace.placement.attach` | `{ tab: string, instance: string }` | `string` containing the placement id |
| `workspace.placement.detach` | `{ placement: string }` | unit, with no bytes after the variant tag |

- WSR-3: Every method response is a method-specific enum whose variant `0 = ok` carries the table's ok payload and whose variant `1 = error` carries `WorkspaceError`, normative byte-for-byte.
- WSR-4: Method response enums are append-only, and existing variant indices never change or recycle.
- WSR-5: String fields carry identifiers or titles exactly as the workspace schema of [14-workspace.md](14-workspace.md) defines them.
- WSR-6: A workspace request is malformed only when canonical postcard or type-shape decoding fails, including missing or extra request structure.
- WSR-16: A malformed request resets the call stream per [../core/03-rpc.md](../core/03-rpc.md) and never produces a `WorkspaceError` response, because the callee cannot decode it far enough to answer.

## Errors

- WSR-7: Enum `WorkspaceError` encodes with exactly these variants in this order, normative byte-for-byte and append-only per [../core/04-sync-state.md](../core/04-sync-state.md) — `0 = unknown_session`, `1 = unknown_tab`, `2 = unknown_placement`, `3 = unknown_instance`, `4 = instance_closing`, `5 = incompatible_surface`, `6 = duplicate_attachment`, `7 = bounds_exceeded`, `8 = unknown_project`, `9 = project_mismatch`.

| Variant | Rejection meaning |
|---|---|
| `unknown_session` | Referenced session id is absent |
| `unknown_tab` | Referenced tab id is absent |
| `unknown_placement` | Referenced placement id is absent |
| `unknown_instance` | Referenced instance id is absent from `/instances` |
| `instance_closing` | Referenced instance is in the `closing` phase |
| `incompatible_surface` | The instance's app does not serve the implicit `main` surface |
| `duplicate_attachment` | The target tab already holds a placement of that instance |
| `bounds_exceeded` | Applying the action would exceed the workspace bounds |
| `unknown_project` | Referenced project id is absent from `/projects` |
| `project_mismatch` | A pane-mode instance's project differs from the target session's project, per WSPC-39 |

- WSR-8: `duplicate_attachment` is judged per `(tab, instance)` pair.
- WSR-17: One instance may hold placements in several tabs at once.

| Order | Check | Applies to |
|---|---|---|
| 1 | First missing reference in request-field order | Every method |
| 2 | `instance_closing` | `workspace.placement.attach` |
| 3 | `incompatible_surface` | `workspace.placement.attach` |
| 4 | `project_mismatch` | `workspace.placement.attach` |
| 5 | `duplicate_attachment` | `workspace.placement.attach` |
| 6 | `bounds_exceeded` | `workspace.session.create`, `workspace.session.rename`, `workspace.tab.create`, `workspace.tab.rename`, `workspace.placement.attach` |

- WSR-9: Validation deterministically evaluates the rows in ascending order and returns the first applicable failure.
- WSR-14: Each worker workspace owner serializes validation and any resulting application of every action as one atomic step across all workspace RPC streams, preventing interleaving or partial application.
- WSR-15: A decodable request with these semantic failures returns `WorkspaceError`.

| Semantic failure | `WorkspaceError` |
|---|---|
| Overlong title, or a create action whose result violates stream bounds | `bounds_exceeded` |
| `instance` value violating ID-25 encoding or naming no present `/instances` record | `unknown_instance` |
| Session, tab, or placement reference naming no present record, including an overbound opaque id | Corresponding `unknown_*` |
| `project` value violating ID-25 encoding or naming no present `/projects` record | `unknown_project` |

- WSR-10: The v1 attach request has no surface field because its surface is implicitly `main`.
- WSR-11: `incompatible_surface` never fires in schema version 1 because SF-2 of [01-view-tree-surfaces.md](01-view-tree-surfaces.md) makes `main` structural for every instance.
- WSR-18: The `incompatible_surface` variant index stays reserved for later schema versions that add a surface field.
- WSR-12: `placement.attach` rejects only `closing` among present lifecycle phases in v1.
- WSR-13: Other present lifecycle phases may attach in v1 and render their own state.
- WSR-22: `project_mismatch` applies only to pane-mode instances in v1.

## Cancellation

Cancellation is stream close or reset per RPC-4 and RPC-19 of [../core/03-rpc.md](../core/03-rpc.md).

- WSR-19: A caller reset or close before the response frame never rolls back an already validated and applied action.
- WSR-20: Cancellation only suppresses the caller-visible response, and the confirmed workspace delta stays authoritative per WSPC-12.
- WSR-21: No request queue exists, and a cancelled call holds no retry or replay state beyond the serialized step of WSR-14.
- WSR-23: Instance finish, close, or kill placement removal is a worker-emitted `/workspace` delta per WSPC-43 and WSPC-44 of [14-workspace.md](14-workspace.md), adds no RPC method, and is unaffected by call cancellation.
- WSR-24: After such removal, any attach naming the removed instance is rejected as `unknown_instance` by the existing checks of WSR-9.
- WSR-26: `workspace.tab.kill` fails only with `unknown_tab`.
- WSR-25: `workspace.tab.close`, `workspace.tab.kill`, and `workspace.session.kill` trigger pane-mode instance closure per [14-workspace.md](14-workspace.md) after committing the workspace removal.
