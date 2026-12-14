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

- PJR-4: Every method response is a method-specific enum whose variant `0 = ok` carries the table's ok payload and whose variant `1 = error` carries `ProjectError`, normative byte-for-byte.
- PJR-5: Method response enums are append-only, and existing variant indices never change or recycle.
- PJR-6: A request that fails canonical postcard or type-shape decoding resets the call stream per [../core/03-rpc.md](../core/03-rpc.md) and never produces a `ProjectError` response.
- PJR-7: No `project.list` method exists, because decks read projects from `/projects` per PJ-14 of [14-project.md](14-project.md).

## Errors

- PJR-8: Enum `ProjectError` encodes with exactly these variants in this order, normative byte-for-byte and append-only — `0 = invalid_folder`, `1 = folder_denied`, `2 = bounds_exceeded`, `3 = duplicate_name`.

| Variant | Rejection meaning |
|---|---|
| `invalid_folder` | `folder` is not absolute, does not exist, or is not a directory |
| `folder_denied` | The canonical folder lies outside the configured worker roots of FS-10 of [04-fs.md](04-fs.md) |
| `bounds_exceeded` | A field or the resulting `/projects` map would exceed the bounds of [14-project.md](14-project.md) |
| `duplicate_name` | `name` equals an existing project name under the comparison of PJ-47 of [14-project.md](14-project.md) |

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

- PJR-9: Validation evaluates the rows in ascending order and returns the first failure.
- PJR-10: Each worker serializes rows 6, 7, and 8 and any resulting application of every project action as one atomic step across all project RPC streams.
- PJR-12: Rows 1 to 5 read only the request and the disk, so a worker may run them concurrently and outside that step.
- PJR-13: A folder check of rows 4 and 5 that does not finish within `PRJ_FOLDER_CHECK_TIMEOUT` fails as `invalid_folder`.
- PJR-14: A slow folder check delays only its own call, never other calls or other decks.

| Constant | Meaning | Value |
|---|---|---|
| `PRJ_FOLDER_CHECK_TIMEOUT` | longest wait for the folder checks of rows 4 and 5 | code const |

## Cancellation

- PJR-11: Cancellation follows WSR-19, WSR-20, and WSR-21 of [14-workspace-rpc.md](14-workspace-rpc.md), reading project action for workspace action, `/projects` for the workspace delta, PJ-32 of [14-project.md](14-project.md) for WSPC-12, and PJR-10 for WSR-14.
