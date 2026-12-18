# Project RPC

Status: draft
Owns: the exact canonical postcard request, response, and application-error schemas of project methods.

Abstract: this child of [14-project.md](14-project.md) defines the byte-exact RPC payloads of the project namespace. Project record ownership and action semantics stay in the parent; framing and close semantics follow [../core/03-rpc.md](../core/03-rpc.md).

## Method schemas

- PJR-1: Request and response payloads encode as canonical postcard per RPC-35 of [../core/03-rpc.md](../core/03-rpc.md).
- PJR-2: Request records encode the fields in table order, normative byte-for-byte.
- PJR-3: Every method is a one-shot call from a deck to a worker per RPC-17 of [../core/03-rpc.md](../core/03-rpc.md).

| Method | Request record | `ok` payload |
|---|---|---|
| `project.create` | `{ name: string, folder: string }` | `string` containing the project id |
| `project.rename` | `{ project: string, name: string }` | unit, with no bytes after the variant tag |
| `project.remove` | `{ project: string }` | unit, with no bytes after the variant tag |

- PJR-4: Every method response is a method-specific enum whose variant `0 = ok` carries the table's ok payload and whose variant `1 = error` carries `ProjectError`, normative byte-for-byte.
- PJR-5: Method response enums are append-only, and existing variant indices never change or recycle.
- PJR-6: A request that fails canonical postcard or type-shape decoding resets the call stream per [../core/03-rpc.md](../core/03-rpc.md) and never produces a `ProjectError` response.
- PJR-7: No `project.list` method exists, because decks read projects from `/projects` per PJ-14 of [14-project.md](14-project.md).

## Errors

- PJR-8: Enum `ProjectError` encodes with exactly these variants in this order, normative byte-for-byte and append-only — `0 = invalid_folder`, `1 = folder_denied`, `2 = bounds_exceeded`, `3 = duplicate_name`, `4 = unknown_project`, `5 = has_sessions`.

| Variant | Rejection meaning |
|---|---|
| `invalid_folder` | `folder` is not absolute, does not exist, or is not a directory |
| `folder_denied` | The canonical folder lies outside the configured worker roots of FS-10 of [04-fs.md](04-fs.md) |
| `bounds_exceeded` | A field or the resulting `/projects` map would exceed the bounds of [14-project.md](14-project.md) |
| `duplicate_name` | `name` equals an existing project name under the comparison of PJ-47 of [14-project.md](14-project.md) |
| `unknown_project` | `project` violates ID-25 encoding or is absent from `/projects` |
| `has_sessions` | At least one session in `/workspace` of [14-workspace.md](14-workspace.md) currently references `project` |

| Order | `project.create` check | Outcome |
|---|---|---|
| 1 | Canonical postcard decode | Stream reset per PJR-6 |
| 2 | `name` within `PRJ_MAX_NAME_BYTES` | `bounds_exceeded` |
| 3 | Requested `folder` within `PRJ_MAX_FOLDER_BYTES` | `bounds_exceeded` |
| 4 | `folder` is absolute and names an existing directory | `invalid_folder` |
| 5 | Canonical `folder` within `PRJ_MAX_FOLDER_BYTES` | `bounds_exceeded` |
| 6 | Canonical `folder` lies within a configured worker root | `folder_denied` |
| 7 | `/projects` holds fewer than `PRJ_MAX_PROJECTS` records | `bounds_exceeded` |
| 8 | `name` differs from every existing project name per PJ-47 of [14-project.md](14-project.md) | `duplicate_name` |

| Order | `project.rename` check | Outcome |
|---|---|---|
| 1 | Canonical postcard decode | Stream reset per PJR-6 |
| 2 | `name` within `PRJ_MAX_NAME_BYTES` | `bounds_exceeded` |
| 3 | `project` is valid ID-25 and present in `/projects` | `unknown_project` |
| 4 | `name` differs from every other project's `name` per PJ-47 of [14-project.md](14-project.md) | `duplicate_name` |

| Order | `project.remove` check | Outcome |
|---|---|---|
| 1 | Canonical postcard decode | Stream reset per PJR-6 |
| 2 | `project` is valid ID-25 and present in `/projects` | `unknown_project` |
| 3 | No session in `/workspace` of [14-workspace.md](14-workspace.md) references `project` | `has_sessions` |

- PJR-9: Validation evaluates each method's table rows in ascending order and returns the first failure.
- PJR-10: Each worker serializes rows 6 to 8 of `project.create`, rows 3 to 4 of `project.rename`, and their store write as one atomic step across all project RPC streams.
- PJR-15: Each worker serializes rows 2 to 3 of `project.remove` and its store write across both project arbitration and workspace arbitration of WSR-14 in [14-workspace-rpc.md](14-workspace-rpc.md).
- PJR-12: Rows 1 to 5 of `project.create`, rows 1 to 2 of `project.rename`, and row 1 of `project.remove` read only the request and the disk, so a worker may run them concurrently outside those serialized steps.
- PJR-13: A folder check of rows 4 and 5 of `project.create` that does not finish within `PRJ_FOLDER_CHECK_TIMEOUT` fails as `invalid_folder`.
- PJR-14: A slow folder check delays only its own call, never other calls or other decks.
- PJR-16: Renaming a project to its own current `name` passes check 4 and succeeds as a no-op.

| Constant | Meaning | Value |
|---|---|---|
| `PRJ_FOLDER_CHECK_TIMEOUT` | longest wait for the folder checks of rows 4 and 5 | code const |

## Cancellation

- PJR-11: Cancellation follows WSR-19, WSR-20, and WSR-21 of [14-workspace-rpc.md](14-workspace-rpc.md), reading project action for workspace action, `/projects` for the workspace delta, PJ-32 of [14-project.md](14-project.md) for WSPC-12, and PJR-10 or PJR-15 for WSR-14.
