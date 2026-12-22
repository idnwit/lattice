# Asynchronous filesystem capability

Status: draft
Owns: the 1.3.0 and 1.4.0 async `fs` capability surface: file handles, open modes, streaming reads and writes, seeking, metadata operations, filesystem usage, atomic writes, etags, errors, and confinement.

Abstract: the `fs` capability exposes project-relative and manifest-declared global filesystem operations through typed async WIT calls and resource handles. The permission wrapper of [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md) checks every operation. Confinement and denied objects follow [04-fs.md](04-fs.md) and [04-fs-roots.md](04-fs-roots.md). Version 1.4.0 adds `statvfs` to the 1.3.0 surface.

## Surface
| Method | Access | Behavior |
|---|---|---|
| `open(path, mode)` | mode | Returns a `file` handle for read, write, or read-write |
| `read-dir(path)` | read | Returns sorted entries plus `truncated` |
| `stat(path)` | read | Returns one metadata entry without following a terminal symlink |
| `statvfs(path)` | statvfs | Returns the `fs-usage` record of the filesystem containing `path` |
| `read-text(path)` | read | Returns UTF-8 text up to `TEXT_READ_MAX_BYTES` |
| `mkdir(path, parents)` | write | Creates one directory or its missing parents |
| `rename(from, to, overwrite)` | write | Renames one path |
| `remove(path, mode, if_match)` | write | Removes one file or empty directory |
| `write-file(path, bytes, if_match)` | write | Atomically writes bytes and returns the new etag |
| `file.read(max)` | read | Reads up to `max` bytes, empty at end of file |
| `file.write(bytes)` | write | Writes all bytes and returns the count |
| `file.seek(offset, whence)` | mode | Seeks and returns the absolute offset |
| `file.stat()` | read | Returns handle metadata |

## Usage record

| Field | Type | Meaning |
|---|---|---|
| `total` | `u64` | Filesystem size in bytes |
| `used` | `u64` | Used bytes of the filesystem |

- FS-39: A request path starting with `/` is global, and every other request path is project-relative per PERM-9.
- FS-40: Open mode `read` requires an existing regular file, `write` creates or truncates, and `read-write` creates or opens without truncating; opening an existing FIFO, socket, device, or other non-regular path fails with `denied` without blocking, a directory fails with `io`, and `read-text` applies the same regular-file check.
- FS-41: A handle operation runs only while its resource handle is live, and dropping the handle closes the file.
- FS-42: `file.read` returns at most `max-bytes` bytes and returns an empty list at end of file.
- FS-43: `file.write` writes all supplied bytes, and its returned count equals the byte list length.
- FS-44: Every read or write chunk is bounded by `MAX_TRANSFER_CHUNK_BYTES`, a larger host chunk returns `too-large`, and guest adapters split larger buffers into bounded requests.
- FS-45: An instance holds at most `MAX_OPEN_HANDLES` live handles, and another open fails with `denied`.
- FS-46: `file.seek` accepts negative offsets for `current` and `end`, and a negative `start` offset fails with `io`.
- FS-47: `write-file` is atomic by writing a temporary file in the target directory and renaming it over the target.
- FS-48: `write-file` with `if-match` requiring a mismatch fails with `changed` and changes nothing.
- FS-49: `write-file` payloads at most `WRITE_MAX_BYTES` are accepted and larger ones fail with `too-large`.
- FS-50: `write-file` replaces a regular file or creates a missing file, and a symlink or directory target fails closed with denied or io.
- FS-51: `mkdir` without `parents` requires an existing parent, and an existing final path returns `exists`.
- FS-52: `mkdir` with `parents` creates missing prefix directories and returns `exists` when the final path exists, including when the final path is a terminal symlink; a non-terminal symlink component still fails with `denied` per FS-62.
- FS-53: `rename` without `overwrite` returns `exists` when the destination exists, and `overwrite` replaces a destination regular file.
- FS-54: `remove` with `permanent` removes a file or symlink, and a nonempty directory fails with `not-empty`.
- FS-55: `remove` with `if-match` requires matching file etag and otherwise fails with `changed`.
- FS-56: `remove` with `trash` mode returns `io` until a trash backend lands.
- FS-57: `read-dir` sorts entries byte-wise by name, omits non-UTF-8 names and unsupported kinds, and caps at `DIR_LISTING_MAX_ENTRIES`.
- FS-58: `read-text` fails with `io` for non-UTF-8 bytes and with `too-large` above `TEXT_READ_MAX_BYTES`.
- FS-59: `stat` returns the requested final path component as entry name, reports empty only for a request naming the project root itself, and never follows a terminal symlink.
- FS-60: A project scope root is the bound project root joined with the matched prefix, and a global scope root is the matched absolute prefix; either scope root may be an exact regular-file target.
- FS-61: Every call and every open-handle operation rechecks root canonical identity, anchored traversal confinement, symlink state, denied objects, and root swaps before acting; an open handle whose path vanished or became a terminal symlink reports `denied`.
- FS-62: A symlink escaping the scope root fails with `denied` when followed, and a terminal symlink is never followed by `stat`, `rename`, `remove`, or `write-file`.
- FS-63: Denied objects of FS-28 and FS-29 are refused by resolved object in project and global scopes.
- FS-64: A mutation during a read-only `query` stage fails with `denied` per [15-wasm-runtime-async.md](15-wasm-runtime-async.md), including a write-only handle seek.
- FS-65: `remove` and `rename` refuse a scope root, project root, exact-file target root, or global target root with `denied`.
- FS-66: Raw providers resolve paths with anchored directory-relative syscalls, and request and denied paths are checked component-wise so sibling string prefixes are not denied or authorized.
- FS-67: A zero-length handle read validates access and the single in-flight handle slot before returning empty.
- FS-68: A write-only handle seek during `query` fails with `denied` because write access is unavailable in that stage.
- FS-69: `statvfs(path)` returns one `fs-usage` record for the filesystem containing the resolved path: `total` is `f_blocks × f_frsize` and `used` is `(f_blocks − f_bfree) × f_frsize`, computed by the host in bytes with checked arithmetic; overflow fails with `io`.
- FS-70: `statvfs` requires a resource grant with access `statvfs` matching the path scope and prefix per [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md); `read`, `write`, and `read-write` grants do not permit it.
- FS-71: `statvfs` applies no regular-file check: any existing path, file, directory, or mount point, reports its containing filesystem; a missing path fails with `not-found` and an ungranted path with `denied`.
- FS-72: `statvfs` returns only the aggregate usage record; no file content and no other metadata cross the boundary.
- FS-73: A global scope root starting with `/proc/self` resolves to `/proc/<pid>` of the worker process on every call; authorization matches the requested `/proc/self` path, and FS-61 and FS-63 apply to the resolved root.

| Error | Meaning |
|---|---|
| `not-found` | Path or required parent does not exist |
| `denied` | Confinement, policy, or limit refused access |
| `exists` | Destination or created path already exists |
| `changed` | `if-match` did not match the current file version |
| `not-empty` | Directory removal requires an empty directory |
| `too-large` | Size exceeds the method or chunk limit |
| `io` | Other local filesystem failure or unsupported mode |

## Open questions
- TBD: what trash location, retention, and restore contract implement `remove` with `trash` mode?
- TBD: does `if-match` apply to directory removal once a trash backend exists?
