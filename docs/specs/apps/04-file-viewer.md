# App: file viewer

Status: draft
Owns: the design and implementation contract of the built-in file extensions: viewers and editors that open one file.

Abstract: a file extension is a `files`-kind app in which one instance views or edits one file of a project. File bytes never enter WASM when a host view can draw them, per [../app_sdk/01-view-tree.md](../app_sdk/01-view-tree.md). User interaction follows the generic mechanisms of the ui layer; its instance mode is `pane` per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).

```mermaid
flowchart LR
    viewer["viewer"] -- "rpc intent" --> runner["runner"]
    runner -- "read_text / write" --> fs["worker fs"]
    runner -- "runner commits read results" --> state["typed state: file text"]
    state --> viewer
    hostview["host view: FileRef::latest(path) — deck host follows the file, reloads on a new etag"] --> viewer
```

| Extension | File types | Reads through | Writes |
|---|---|---|---|
| Code editor | `.rs`, `.py`, `.swift`, `.toml`, `.ts`, `.json`, `.md`, `.csv` | `read_text` per [../app_sdk/04-fs.md](../app_sdk/04-fs.md) | `write(path, bytes, if_match)` |
| Markdown viewer | `.md` | `read_text` | none |
| Image viewer | `.png`, `.jpg`, `.gif`, `.webp`, `.svg` | `View::image(FileRef::latest(p))` | none |
| Audio player | `.wav`, `.mp3`, `.flac`, `.ogg` | `View::media(.., kind)` with `FileRef` | none |
| Video player | `.mp4`, `.webm`, `.mov` | `View::media(.., kind)` with `FileRef` | none |
| Browser | links and forwarded ports | `View::browser(..)` | none |

1. Markdown, image, audio, and video viewers are defaults for their listed types.
2. An explicit open-with choice overrides the default.
3. Media extensions need no WASM byte path: the host view follows the file and fetches bytes outside WASM per [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
4. The code editor writes with `if_match`: a stale etag fails with `changed` and changes nothing per [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
5. A worker-side change after open requires explicit conflict resolution.
6. Browser requests use the session forward defined by [05-port-forwarding.md](05-port-forwarding.md).

## Contract use

Methods, errors, size limits, and `FileRef` semantics are owned by [../app_sdk/04-fs.md](../app_sdk/04-fs.md) and are not restated here.

| Extension | Shape | Sketch |
|---|---|---|
| Markdown viewer | read-only | `read_text(p)`; render markdown |
| Image viewer | read-only | render `View::image(FileRef::latest(p))` |
| Code editor | read-write | `read_text(p)`; save with `write(path, bytes, if_match)` |

1. Read-only extensions hold no worker-side state beyond the path in their params.
2. File content shown in a viewer lives in the typed state tree per FS-20 of [../app_sdk/04-fs.md](../app_sdk/04-fs.md).
3. Host-view bytes never enter WASM per [../app_sdk/01-view-tree.md](../app_sdk/01-view-tree.md).

## Open-with resolution

1. One default extension resolves each type.
2. An explicit open-with choice overrides the default.
3. Opening a link creates a browser-extension instance.

## Conflict model

1. The editor holds the etag of the version it displays.
2. A save with a stale etag fails with `changed`; nothing is written.
3. Reload and keep-local are the user-facing outcomes; their exact behavior is TBD.

## Open questions

- TBD: what identifies the worker-side change for conflict detection; is the etag enough?
- TBD: what are the exact reload and keep-local outcomes?
- TBD: what error is returned when no extension can open a file?
- TBD: what rule detects binary files?
- TBD: does the editor need a runner for shared edit state, or do viewer-only extensions suffice?
- TBD: is the browser extension part of this app or of the port-forwarding app (it renders forwarded ports)?
- TBD: app ids of the individual extensions: one package per extension or one package with several kinds?
