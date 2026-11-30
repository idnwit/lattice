# Capability: fs

Status: draft
Owns: the app-facing file contract: methods, needs, permission, `FileRef`.
Id: `dev.lattice.fs`, version 1. Sides: runner, viewer. Internals: [14-fs.md](../architecture/14-fs.md), [15-fs-watch.md](../architecture/15-fs-watch.md). Decision: D59.

## Methods

Fire and forget (18-capabilities.md › Contract). Effects show up in the needs below.

| Method | Errors (`FsError`) |
|---|---|
| `mkdir(path, parents)` | `exists`, `not_found`, `denied`, `io` |
| `rename(from, to, overwrite)` | `exists`, `not_found`, `denied`, `io` |
| `remove(path, mode: Trash \| Permanent, if_match)` | `not_found`, `not_empty`, `changed`, `denied`, `io` |
| `write(path, bytes, if_match)` | `changed`, `too_large`, `denied`, `io`. Atomic: temp file, then rename. At most one sync frame, 1 MiB (proposed) |

1. Paths are `RelPath`s, relative to the project root (14-fs.md › Contract). Guests never see absolute paths.
2. `if_match` set and the current etag differs: the call fails with `changed` and changes nothing.
3. TBD: `if_match` on `remove` of a directory, since `Etag` is file-only?
4. A viewer call goes straight to the worker's `prj/<prj>/fs` target through the deck host. No runner sits in between.
5. Larger writes use the `FsWrite` stream of the host. TBD: an app method for it?

## Needs

| Need | Env value | Backed by |
|---|---|---|
| `Fs::dir(path)` | `Got<&Dir>`: entries by name, `truncated` | Dir stream `prj/<prj>/dir/<id>` |
| `Fs::file(path)` | `Got<&Entry>` | File stream `prj/<prj>/file/<id>` |
| `Fs::text(path)` | `Got<&Text>` | File stream plus one `FsRead` per etag change |

1. A listing holds at most 5000 entries (proposed); `truncated` says more exist.
2. `Fs::text` reads at most 1 MiB per file (proposed). The guest text cache holds at most 8 MiB per instance (proposed). Above either: `Failed(too_large)`.
3. A deleted path gives `Failed(not_found)`. It recovers by itself when the path exists again (15-fs-watch.md, rules 10–11).

## `FileRef`

`FileRef::latest(path)` names a file for a host view (18-capabilities.md › Host views). The deck host follows the file stream, fetches bytes with `FsRead`, and reloads on a new etag. Bytes never enter WASM. TBD: preview cache byte cap on the deck?

## Permission

```toml
[caps."dev.lattice.fs"]
version = 1
read  = ["{project}"]    # dir, file, text, FileRef
write = ["{project}"]    # mkdir, rename, remove, write
```

1. The host impl checks every call and need against the scope bound to the principal `iid`. The deck host checks early; the worker check is the authority.
2. The Lattice data dir and `~/.ssh` are never reachable, whatever the root (specs/12-projects.md, rule 20).

## Examples

Not final syntax.

| App | Manifest | Sketch |
|---|---|---|
| Markdown preview | `runner = "none"`, `read` | `needs`: `n.add(Fs::text(p))`. `render`: `env.get::<Fs>().text(p).view(markdown)` |
| Image viewer | `runner = "none"`, `read` | `render`: `View::image(FileRef::latest(p))` |
| File tree (`files`) | `read`, `write`, `dev.lattice.kv` | The runner state holds the expanded set and persists it to worker KV. Viewer `needs`: `Fs::dir(d)` for each expanded `d` in runner state. Rename: `cx.call::<Fs>().rename(..)` |
| TODO counter | `read` | Runner `needs`: `Fs::text("TODO.md")`. `on_env` counts `- [ ]` lines into state; no replayed hook reads it |

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All planned.

1. A call or need outside the principal's scope fails with `denied`. Check: test `an_fs_call_outside_its_scope_is_denied`.
2. A principal of another project is `denied`. Check: test `an_iid_of_another_project_is_denied`.
3. A failed `if_match` changes nothing. Check: proptest `a_stale_if_match_changes_nothing`.
4. Confinement and data dir: 14-fs.md › Invariants.
