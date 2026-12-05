# File system

Status: draft
Owns: the app-facing project file capability: methods, needs, paths, etags, errors, limits, and `FileRef`.
Capability id: `dev.lattice.fs`, version 1. Sides: runner and viewer.

## Design

Apps access project files through scoped methods and synchronized needs.

```text
methods: mkdir │ rename │ remove │ write
needs:   dir(path) │ file(path) │ text(path)
host view: FileRef::latest(path)
```

1. Every path is a `RelPath` beneath the instance's project root.
2. Read access covers directory, metadata, text, and file references.
3. Write access covers create, rename, remove, and write methods.
4. File writes are atomic; stale conditional mutations change nothing.
5. `if_match` compares etags and protects against stale writes.
6. Host-view file bytes never pass through viewer WASM.
7. Deleted watched paths recover automatically when they exist again.
8. The Lattice data directory and `~/.ssh` are never reachable through this capability.

## Details

### Permission

```toml
[caps."dev.lattice.fs"]
version = 1
read  = ["{project}"]
write = ["{project}"]
```

| Field | Enables |
|---|---|
| `read` | `Fs::dir`, `Fs::file`, `Fs::text`, `FileRef` |
| `write` | `mkdir`, `rename`, `remove`, `write` |

1. `{project}` resolves to the project bound to the calling instance.
2. The deck may reject invalid calls early.
3. The worker check is authoritative.
4. An instance cannot use another instance's project scope.
5. TBD: Are read and write scopes ever permitted to differ from `{project}`?

### Paths and entries

| Type | Contract |
|---|---|
| `RelPath` | Relative, non-absolute, no `..`, no NUL, non-empty segments, at most 4096 bytes proposed |
| `Etag` | File-version identity from device, inode, size, modification time, and change time |
| `Entry` | `{name, kind, size, mtime, etag}` |
| `Entry.kind` | `file`, `dir`, or `symlink` |

1. The empty path names the project root.
2. Symlinks are listed as entries.
3. A symlink that escapes the root is never followed.
4. Equal etags mean the same file version.
5. Etags exist for files only.
6. TBD: Is `.` as a path segment rejected or normalized?
7. TBD: Does `if_match` apply to directory removal?

### Methods

| Method | Errors |
|---|---|
| `mkdir(path, parents)` | `exists`, `not_found`, `denied`, `io` |
| `rename(from, to, overwrite)` | `exists`, `not_found`, `denied`, `io` |
| `remove(path, mode, if_match)` | `not_found`, `not_empty`, `changed`, `denied`, `io` |
| `write(path, bytes, if_match)` | `changed`, `too_large`, `denied`, `io` |

1. `mode` is `Trash` or `Permanent`.
2. `write` is atomic: readers see old content or new content.
3. Small writes fit in one platform frame.
4. The proposed small-write limit is 1 MiB.
5. Larger writes use a host byte stream.
6. TBD: Does the app SDK expose large writes as the same method or a separate method?
7. A stale `if_match` fails with `changed` and changes nothing.
8. Success has no return value; mutations become visible through file needs.

### Needs

| Need | Env value | Meaning |
|---|---|---|
| `Fs::dir(path)` | `Got<&Dir>` | Entries by name and a `truncated` flag |
| `Fs::file(path)` | `Got<&Entry>` | Metadata of one file |
| `Fs::text(path)` | `Got<&Text>` | Text content for one file |

1. A directory listing holds at most 5000 entries, proposed.
2. `truncated` marks entries omitted by that cap.
3. `Fs::text` reads at most 1 MiB per file, proposed.
4. The guest text cache holds at most 8 MiB per instance, proposed.
5. Above either text limit, the value is `Failed(too_large)`.
6. A missing path produces `Failed(not_found)`.
7. When the path exists again, the same need recovers without app intervention.
8. TBD: Is `Text` guaranteed valid UTF-8, or does it carry lossy-decoding metadata?

### `FileRef`

`FileRef::latest(path)` names the current version of a project file for a host view.

1. The deck host follows file metadata and fetches bytes itself.
2. The deck host reloads when the etag changes.
3. Bytes never enter viewer WASM.
4. `FileRef` is a reference, not a snapshot promise.
5. TBD: Is there a pinned form such as `FileRef::etag(path, etag)`?
6. TBD: What is the deck preview cache byte cap?

### Error model

| Error | Meaning |
|---|---|
| `not_found` | Path or required parent does not exist |
| `exists` | Destination already exists |
| `denied` | Grant, scope, or confinement refused access |
| `changed` | `if_match` did not match current version |
| `not_empty` | Directory removal requires empty contents |
| `too_large` | Size exceeds the method or need limit |
| `io` | Other local file-system failure |

1. Error codes are stable snake-case values.
2. Error detail text is diagnostic only and not part of the compatibility contract.
3. TBD: Are method errors delivered as `fs.<code>` or bare `<code>` inside `CapError`?

### Use patterns

| App pattern | Manifest | SDK shape |
|---|---|---|
| Markdown preview | `read` | Need `Fs::text(path)` and render markdown |
| Image viewer | `read` | Render host image with `FileRef::latest(path)` |
| File tree | `read`, `write`, worker KV | Keep expansion in app state; need expanded directories |
| TODO counter | `read` | Need `Fs::text("TODO.md")`; count in runner `on_env` |

Viewer-only examples may use `runner = "none"` when no shared runner state is needed.

### Confinement boundary

1. Capability APIs never pass absolute paths to guest code.
2. The platform denies the Lattice data directory for every root.
3. The platform denies `~/.ssh` for every root.
4. Denial uses the resolved object, not only textual path comparison.
5. Known platform limitation: a hard link to a single file inside a denied directory may evade object-based checks.
6. App authors must treat file contents as untrusted input.

### Invariants

1. Calls or needs outside the instance scope fail with `denied`.
2. An instance cannot access another project's files.
3. A stale `if_match` changes nothing.
4. Readers never observe a partial write.
5. A symlink escape never exposes data outside the project root.
6. File bytes fetched for host views never enter viewer WASM.

### Open questions

- TBD: What is the exact Rust shape of `Dir`, `Entry`, `Text`, `RelPath`, and `Etag`?
- TBD: Does `rename` expose a replacement etag or rely on needs?
- TBD: What write reply carries the new etag after a large write?
- TBD: What is the largest accepted write?
- TBD: How does trash behave on a worker without a desktop environment or across file systems?
- TBD: Should metadata needs expose symlink targets inside the root?
- TBD: How are small write payloads transported when their bytes originate inside WASM?
