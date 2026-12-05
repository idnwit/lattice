# App: file viewer

Status: draft
Owns: the design and implementation contract of the built-in file extensions: viewers and editors that open one file.
Capability contract: [../app_sdk/core/fs.md](../app_sdk/core/fs.md). UX: [../ui/files-ports-ide.md](../ui/files-ports-ide.md).

## Design

A file extension is a `files`-kind app that opens one file of a workspace. One instance views or edits one file. File bytes never enter WASM when a host view can draw them.

```
viewer ── needs: Fs::text(path) or host view FileRef::latest(path)
  ▲            │
  └── text replica ──┘         deck host follows the file stream, reloads on a new etag
```

| Extension | File types | Reads through | Writes |
|---|---|---|---|
| Code editor | `.rs`, `.py`, `.swift`, `.toml`, `.ts`, `.json`, `.md`, `.csv` | `Fs::text` | `write(path, bytes, if_match)` |
| Markdown viewer | `.md` | `Fs::text` | none |
| Image viewer | `.png`, `.jpg`, `.gif`, `.webp`, `.svg` | `View::image(FileRef::latest(p))` | none |
| Audio player | `.wav`, `.mp3`, `.flac`, `.ogg` | `View::media(.., kind)` with `FileRef` | none |
| Video player | `.mp4`, `.webm`, `.mov` | `View::media(.., kind)` with `FileRef` | none |
| Browser | links and forwarded ports | `View::browser(..)` | none |

1. Markdown, image, audio, and video viewers are defaults for their listed types. An explicit open-with choice overrides the default.
2. Media extensions need no WASM byte path: the host view follows the file stream and fetches bytes outside WASM (`FileRef`, capabilities draft).
3. The code editor writes with `if_match`: a stale etag fails with `changed` and changes nothing.
4. A worker-side change after open requires explicit conflict resolution.
5. Browser requests use the session forward defined by [port-forwarding.md](port-forwarding.md).

## Details

### Capability use

From [../app_sdk/core/fs.md](../app_sdk/core/fs.md):

| Extension | Manifest (proposed) | Sketch |
|---|---|---|
| Markdown viewer | `runner = "none"`, `read` | need `Fs::text(p)`; render `env.get::<Fs>().text(p).view(markdown)` |
| Image viewer | `runner = "none"`, `read` | render `View::image(FileRef::latest(p))` |
| Code editor | `read`, `write` | need `Fs::text(p)`; save with `write(path, bytes, if_match)` |

1. `runner = "none"` extensions hold no worker-side state: params carry the path, needs carry the content.
2. `Fs::text` reads at most 1 MiB per file (proposed). The guest text cache holds at most 8 MiB per instance (proposed). Above either: `Failed(too_large)`.
3. `write` is atomic on the worker: temp file, then rename. Small writes travel in one sync frame, at most 1 MiB (proposed); larger writes use the `FsWrite` stream of the host.
4. `FileRef::latest(path)` names a file for a host view. Bytes never enter WASM.

### Open-with resolution

1. One default extension resolves each type.
2. An explicit open-with choice overrides the default.
3. Opening a link creates a browser-extension instance.

### Conflict model

1. The editor holds the etag of the version it displays.
2. A save with a stale etag fails with `changed`; nothing is written.
3. Reload and keep-local are the user-facing outcomes; their exact behavior is TBD (open question).

### Open questions

- TBD: what identifies the worker-side change for conflict detection; is the etag enough?
- TBD: what are the exact reload and keep-local outcomes?
- TBD: what error is returned when no extension can open a file?
- TBD: what are the large-file limits for each extension?
- TBD: what rule detects binary files?
- TBD: is `runner = "none"` confirmed for viewer extensions, or does the editor need a runner for shared edit state?
- TBD: preview cache byte cap on the deck for `FileRef` (capabilities draft)?
- TBD: is the browser extension part of this app or of the port-forwarding app (it renders forwarded ports)?
- TBD: app ids of the individual extensions: one package per extension or one package with several kinds?
