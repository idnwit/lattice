# App: files manager

Status: draft
Owns: the design and implementation contract of the built-in file tree app.
Capability contracts: [../app_sdk/core/fs.md](../app_sdk/core/fs.md), [../app_sdk/core/kv.md](../app_sdk/core/kv.md). UX: [../ui/files-ports-ide.md](../ui/files-ports-ide.md).

## Design

The files manager is the tree view of one workspace's files on a worker. It is an ordinary app on the filesystem capability: it holds no file bytes itself and never sees absolute paths.

```
viewer ── cx.call::<Fs>() ──▶ worker fs service (mkdir, rename, remove, write)
  ▲    └─ cx.app() ──▶ runner (expand, collapse, selection intent)
  └──── Got<&Dir> per expanded directory ◀── need Fs::dir(path)
```

| Item | Value |
|---|---|
| Id | TBD: `dev.lattice.files`? |
| Kind | `files` |
| Spawn | none: no process of its own |
| Capabilities | `dev.lattice.fs` (`read`, `write`), `dev.lattice.kv` (proposed) |

1. Paths are `RelPath`s relative to the workspace root. The app never handles absolute paths.
2. The runner state holds shared intent: the expanded set and the selection. It persists the expanded set to worker KV.
3. File operations are capability calls, fire and forget. Their effects arrive in the directory needs; the app never applies them locally.
4. The Lattice data dir and `~/.ssh` are never reachable, whatever the root.
5. Opening a file creates an instance of the resolved extension ([file-viewer.md](file-viewer.md)). The tree itself never renders file contents.

## Details

### Capability use

From [../app_sdk/core/fs.md](../app_sdk/core/fs.md):

| Use | Call or need | Notes |
|---|---|---|
| List a directory | need `Fs::dir(path)` per expanded directory | `Got<&Dir>`: entries by name, `truncated` past 5000 entries (proposed) |
| Create directory | `mkdir(path, parents)` | Errors: `exists`, `not_found`, `denied`, `io` |
| Rename or move | `rename(from, to, overwrite)` | Errors: `exists`, `not_found`, `denied`, `io` |
| Delete | `remove(path, mode: Trash \| Permanent, if_match)` | Errors: `not_found`, `not_empty`, `changed`, `denied`, `io` |
| Persist expanded set | `ctx.call::<Kv>().put(..)` in the runner | Scope: one per (install identity, workspace) |

1. A deleted path shows `Failed(not_found)` in its need. It recovers by itself when the path exists again.
2. `if_match` set and the current etag differs: the call fails with `changed` and changes nothing.
3. Expanding a directory adds a need; collapsing removes it. Needs are redeclared per render pass.

### Reducers

The app's own interface carries shared intent only. TBD: exact action set. Candidates:

| Reducer | Behavior |
|---|---|
| `expand(path)` | Add `path` to the expanded set; persist to worker KV |
| `collapse(path)` | Remove `path` from the expanded set; persist |
| `select(path)` | Set the selection shared across decks |

### Errors and conflicts

1. A failed capability call shows a host toast by default; `.tagged(k)` opts into `UiEvent::CapFailed` (capabilities draft).
2. A worker-side change after open requires explicit conflict resolution in the extension, not in the tree.

### Open questions

- TBD: which filesystem capability actions does the app platform expose?
- TBD: `if_match` on `remove` of a directory, since `Etag` is file-only (capabilities draft)?
- TBD: which capability saves a worker file to the local disk of a deck (capabilities draft `README`)?
- TBD: exact reducer names, payloads, and validation for expand, collapse, and select?
- TBD: is a new empty file created through `write(path, bytes, if_match)` with empty bytes, or is a dedicated `create` action needed?
- TBD: the workspace-vs-project term for the capability scope root (see [README.md](README.md) › Open questions)?
