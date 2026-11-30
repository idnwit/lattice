# 06 — Files and extensions

Status: draft
Owns: file tree, opening content, delete, previews, extensions, browser panes.
File service: [architecture/14-fs.md](../architecture/14-fs.md), [15-fs-watch.md](../architecture/15-fs-watch.md). Projects: [12-projects.md](12-projects.md). Capability: [caps/fs.md](../caps/fs.md). Decision: D59.

## Summary

Files live on the worker, inside a project root. Bytes stream from the worker over P2P, on their own QUIC streams.
An **extension** is a `files`-kind app ([architecture/06-apps.md](../architecture/06-apps.md)). It runs in the WASM sandbox with the permissions in its manifest.
Preview bytes never pass through an extension's WASM: the deck host fetches them.

## File tree

1. The right panel shows the file tree of the selected session's project. Selecting a session of another project switches it.
2. One `files` instance serves a project. Every session of that project shares it (architecture/15-fs-watch.md › The `files` app).
   Its runner keeps the expanded set in its KV store, so the set survives a worker restart.
3. Expanded folders are shared: expanding a folder on one deck expands it on every deck (owner decision).
4. The tree updates live when files change on the worker, within the debounce of 100 ms (proposed) plus the link RTT.
5. A folder with more than 5000 entries (proposed) shows the first 5000 and a `truncated` notice. TBD: wording and sort order of the cut?
6. Paths shown are relative to the project root. A symlink that points outside the root is listed but does not open.
7. TBD: design canvas and simulator update (design-change.md): project header of the tree, shared expansion, truncated notice.

## Opening content

1. Double-click a file → open as a tab with the default extension.
2. Drag a file → drop zone: `Split right`, `Below`, or `tab`.
3. Right-click → Open, Open to the Right, Open Below, OPEN WITH <extension>, Manage extensions…, Open in IDE ▸, Copy path, Reveal in Files, Move to Trash, Delete permanently.
4. `lo <file>` in a worker shell opens the file in a new tab on the attached deck.
5. Terminal URL hover → Open in browser tab `↵`, Open browser to the Right, Open browser Below, Copy link. A forward it needs is a deck host action of the user, never an app forward (04-ports.md, rule 7).
6. `+` new-tab menu: Terminal `⌥T`, Browser, Agent · <name>, Open file….
7. Mobile: long-press a file → Open as tab, Open as pane in this tab, OPEN WITH, OPEN IN IDE ON DESKTOP.
8. Image hover (desktop) → preview card: name, dimensions, size. Click opens; Space = fullscreen.

## Delete

1. `Move to Trash` moves the entry to the worker's OS trash: macOS `~/.Trash`, Linux the XDG trash spec.
2. `Delete permanently` asks for confirmation first. Then it deletes the entry.
3. Both fail with `changed` when the file changed since the tree listed it. TBD: how is that shown?
4. TBD: trash on a worker without a desktop environment?
5. TBD: design canvas and simulator update (design-change.md): both menu items, the confirmation, key chords.

## Previews

| Content | How it renders | Bytes |
|---|---|---|
| Image | `View::image(FileRef::latest(p))` | The deck host reads the whole file |
| Markdown | Viewer renders `env.get::<Fs>().text(p)` | `Fs::text`: at most 1 MiB per file (proposed) |
| Audio, video | `View::media(FileRef::latest(p), kind)` | Ranged reads; seek opens a new range |
| Web (static HTML) | `View::web_file(..)`: one file | `lattice-fs://` scheme handler, read-only |

1. A viewer names the file as `FileRef::latest(path)`. The deck host fetches and caches it by `(path, etag)` (caps/fs.md › `FileRef`).
2. A file that changes on the worker gets a new etag. The host reloads the preview from the new version.
3. A file that is deleted shows the host's not-found view. It recovers when the file exists again.
4. The image viewer and the markdown preview are viewer-only apps (`runner = "none"`, architecture/18-capabilities.md › Manifest).
5. Web preview is file-level only. Relative resources resolve inside the project scope.
6. Page JavaScript gets no Lattice bridge. TBD: may previewed pages reach the network?
7. The audio mel spectrogram is computed on the deck from the whole file. Above 16 MiB (proposed) the player shows no spectrogram.
8. TBD: design canvas and simulator update (design-change.md): the no-spectrogram and not-found states.

## Extensions

1. Each extension declares the file types it opens. One default per type opens on double-click; others under Open With.
2. Extension settings sync across devices.
3. Built-in set:

| Extension | Types |
|---|---|
| Code editor | `.rs .py .swift .toml .ts .json .md .csv …` |
| Markdown viewer | `.md` (default) |
| Image viewer | `.png .jpg .gif .webp .svg` (default) |
| Audio player | `.wav .mp3 .flac .ogg` (default). Waveform + 64-band mel spectrogram 0–8 kHz, click to seek |
| Video player | `.mp4 .webm .mov` (default). Filmstrip, frame step, speed |
| Browser | links, forwarded ports |

4. Community examples: CSV table (`.csv .tsv`), Hex viewer (any file). Packaging and sandbox: app manifest. v1 install is local via the `lattice` CLI (architecture/06-apps.md › v1 scope).
5. An extension reads and writes files only inside its project, with the `read` and `write` scopes of `dev.lattice.fs` (caps/fs.md › Permission).

## Code editor save

1. `⌘S` saves to the worker. Unsaved tab shows `●`.
2. A save is `cx.call::<Fs>().write(path, bytes, if_match).tagged(k)` with the etag the editor loaded. The worker writes atomically: temp file, then rename.
3. File changed on the worker since open (`CapFailed` with `changed`) → conflict bar `Reload` / `Keep mine`. `Keep mine` saves without `if_match`.

## Browser pane

1. Address bar shows the route (`⇄ build-01 localhost:3000/peers`). Requests go through a port of the project (04-ports.md).
2. The browser pane reaches ports through the `DeckProxy` listener on every deck (architecture/19-deck-proxy.md). On iOS it needs iOS 17+ and works in the foreground only.

## Open questions

- TBD: large-file limits for editor and viewers.
- TBD: binary detection rule for the default extension.
- TBD: preview cache byte cap on the deck?
