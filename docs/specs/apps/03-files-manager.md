# App: files manager

Status: draft
Owns: the design and implementation contract of the built-in file tree app.

Abstract: the files manager is the tree view of one project's files on a worker. It is an ordinary app on the file-system contract of [../app_sdk/04-fs.md](../app_sdk/04-fs.md): it holds no file bytes itself and never sees absolute paths. User interaction follows the generic mechanisms of the ui layer.

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc: expand / collapse / select" --> runner["runner"]
    runner -- "mkdir / rename / remove / write" --> fs["worker fs"]
    runner -- "read_dir results committed into the state tree" --> state["typed state: entries per expanded dir"]
    state --> viewer
```

| Item | Value |
|---|---|
| Id | `dev.lattice.files` |
| Kind | `files` |
| Instance mode | `project` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md) |
| Spawn | none: no process of its own |
| API & capability | `lattice:app@1.2.0` (`fs-read` on `project:/`) in the read-only first slice |
| Contracts | [../app_sdk/04-fs.md](../app_sdk/04-fs.md), [../app_sdk/05-app-state.md](../app_sdk/05-app-state.md) |

1. Paths are `RelPath`s relative to the project root per [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
2. The runner state holds shared intent: the expanded set and the selection.
3. In the read-only first slice, the viewer contributes its tree under `@ext/tools`, using `fs-read` (`read_dir`) only; file-viewer opening ([04-file-viewer.md](04-file-viewer.md)), `app-state` persistence (API `1.4.0`), and mutations stay deferred.
4. File operations are rpc calls whose effects return through later `read_dir` results; the app never applies them locally.
5. Opening a file creates an instance of the resolved extension ([04-file-viewer.md](04-file-viewer.md)) once file viewing lands.
6. The tree itself never renders file contents.

## Contract use

Methods, errors, and limits are owned by [../app_sdk/04-fs.md](../app_sdk/04-fs.md) and are not restated here.

| Use | Method | Slice |
|---|---|---|
| List a directory | `read_dir(path)` for root and each expanded directory | Read-only first slice |
| Create directory | `mkdir(path, parents)` | Deferred (R8.6) |
| Rename or move | `rename(from, to, overwrite)` | Deferred (R8.6) |
| Delete | `remove(path, mode, if_match)` | Deferred (R8.6) |
| Persist expanded set | project `app-state` directory via `fs` per [../app_sdk/05-app-state.md](../app_sdk/05-app-state.md) | Deferred (API `1.4.0`) |

1. Expanding a directory adds it to the expanded set; collapsing removes it and its cached descendant listings.
2. The runner commits `read_dir` entries for the root and each expanded directory into the typed state tree per [../core/04-sync-protocol.md](../core/04-sync-protocol.md).
3. File content shown in a viewer lives in the typed state tree per FS-20 of [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
4. TBD: how the runner learns of worker-side changes is an open question of [../app_sdk/04-fs.md](../app_sdk/04-fs.md).

## Actions

The app's own interface carries shared intent only.

| Action | Behavior |
|---|---|
| `expand(path)` | Add valid relative `path` to the expanded set and read its entries |
| `collapse(path)` | Remove `path` and descendant expanded paths |
| `select(path)` | Set the selection shared across decks |
| `refresh` | Re-read root and currently expanded directories |

## Errors and conflicts

1. Method errors and their meanings follow [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
2. A worker-side change after open requires explicit conflict resolution in the extension, not in the tree.

## Open questions

- TBD: what exact payload encoding and limits tighten the mutation slice in R8.6?
- TBD: is a new empty file created through `write` with empty bytes, or is a dedicated create action needed?
- TBD: how does a user save a worker file to the local disk of a deck?
