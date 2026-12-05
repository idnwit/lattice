# 04 — Files, ports, and IDE access

Status: draft
Owns: file browsing, content viewers, extensions, browser panes, port forwards, and IDE access.

Canonical chords live in [keyboard.md](keyboard.md).

## Design

Files, ports, and IDE access are workspace-adjacent tools built on app capabilities.

```text
file tree ─▶ file viewer/editor
ports    ─▶ deck-local forward ─▶ browser pane
IDE      ─▶ approved SSH tunnel ─▶ desktop IDE
```

| Surface | Contract |
|---|---|
| Files | Worker files remain authoritative; viewers resolve by type |
| Ports | Detection is shared; enablement is deck-local |
| IDE | Opening requires explicit SSH approval |
| Mobile | Actions move into sheets; IDE may hand off to desktop |

## Details

### Files

Files live on the worker. Bytes stream from the worker over the link.

- Double-click opens a file as a tab with the default extension.
- Dragging a file shows drop zones: `Split right`, `Below`, or `tab`.
- Right-click opens Open, Open to the Right, and Open Below.
- The menu also offers OPEN WITH, Manage extensions, Open in IDE, Copy path, and Reveal in Files.
- `lo <file>` in a worker shell opens the file in a new deck tab.
- Terminal URL hover offers `Open in browser tab ↵`, `Open browser to the Right`, `Open browser Below`, and `Copy link`.
- Image hover shows a preview card with name, dimensions, and size.
- Space opens the image fullscreen.

TBD: where `lo <file>` lives. TBD: large-file limits. TBD: binary detection rule.

### Extensions

An extension is a `files`-kind app. It declares the file types it opens.

- One default extension opens on double-click.
- Other matching extensions appear under Open With.
- Extension settings sync across devices.
- Community extensions can be installed locally through the CLI.
- Community examples include CSV table and Hex viewer.

Built-ins:

| Extension | Types |
|---|---|
| Code editor | Source, config, data, and text files |
| Markdown viewer | `.md` by default |
| Image viewer | `.png .jpg .gif .webp .svg` |
| Audio player | `.wav .mp3 .flac .ogg` |
| Video player | `.mp4 .webm .mov` |
| Browser | Links and forwarded ports |

The audio player shows waveform and a 64-band mel spectrogram from 0–8 kHz.
The video player shows filmstrip, frame step, and speed.

### Code editor

- Save writes to the worker.
- An unsaved tab shows `●`.
- If the worker file changed, a conflict bar offers `Reload` and `Keep mine`.

### Browser pane

- The address bar shows route and target, such as `⇄ build-01 localhost:3000/peers`.
- Requests go through the session's port forward.

### Ports

Port forwards map a worker port to a deck localhost port. They belong to the session.

- `latticed` detects new listeners. They appear dimmed until enabled.
- `+ Forward port…` pins a manual forward.
- Local port defaults to the remote port. The user can remap it.
- A local-port conflict shows `conflict` and meta `local :8080 in use`.
- The conflicting toggle stays disabled.
- `Enable all` and `Disable all` act on non-conflicting rows.
- Enabled forwards return when the session reopens on any device.
- Opening a localhost link forwards the port automatically when needed.
- The session row shows `⇄ n` for enabled forwards.
- The status bar shows `⇄ n ports`.

Port states:

| State | Meaning |
|---|---|
| `live` | Forward is active |
| `off` | Detected or configured, not active |
| `conflict` | Local port is taken |

On mobile, live ports open in the in-app browser. Long-press copies the URL.

TBD: UDP support. TBD: which session owns a forward from another worker's pane.

### IDE access

Desktop IDEs connect to a worker over SSH through the Lattice tunnel.

- Each worker has host alias `<worker>.lattice`.
- First use asks `Allow SSH access to build-01?`.
- Choices are `Cancel` and `Enable & open in VS Code`.
- The grant equals the power of opening a terminal.
- Removing the device revokes the grant.
- Entry points include file menus, session menus, and the worker panel.
- IDE targets are VS Code, Cursor, Zed, and JetBrains Gateway.
- The worker panel lists live IDE sessions, path, and origin device.
- Mobile cannot run an IDE. It can choose `OPEN IN IDE ON DESKTOP`.
- Fallbacks are `Copy URI` and `Copy ssh command`.

TBD: how the deck installs the SSH alias. TBD: mobile-to-desktop handoff transport.

### Mobile

- Long-press a file for Open as tab, Open as pane, OPEN WITH, or OPEN IN IDE ON DESKTOP.
- Splits use swipeable pages.
- Ports open in the in-app browser.
- File rows and sheets use at least 44px targets.
