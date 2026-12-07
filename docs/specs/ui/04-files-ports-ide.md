# 04 — Files, ports, and IDE access

Status: draft
Owns: file browsing screens, viewer flows, browser pane UX, port forward UI flows, and IDE access UX.

Abstract: files, ports, and IDE access are workspace-adjacent tools whose capability contracts live in the app sdk. File methods, limits, and `FileRef` are owned by [../app_sdk/04-fs.md](../app_sdk/04-fs.md); forward lifecycle, port states, and browser connectivity by [../app_sdk/06-ports.md](../app_sdk/06-ports.md); IDE opening is composition of port forwarding, the `open` effect of [../app_sdk/08-effects.md](../app_sdk/08-effects.md), and extension surfaces rather than a contract of its own. This spec defines only what the user sees and does; canonical chords live in [07-keyboard.md](07-keyboard.md).

```mermaid
flowchart LR
    files["file tree"] --> viewer["file viewer/editor"]
    ports["ports"] --> forward["deck-local forward"]
    forward --> browser["browser pane"]
    ide["IDE"] --> ssh["approved SSH tunnel"]
    ssh --> desktop["desktop IDE"]
```

| Surface | Contract |
|---|---|
| Files | Worker files remain authoritative; viewers resolve by type |
| Ports | Detection display is shared; enablement UI is deck-local |
| IDE | Opening requires explicit SSH approval |
| Mobile | Actions move into sheets; IDE may hand off to desktop |

## File browsing

- FP-1. Files live on the worker, and bytes stream from the worker over the link.
- FP-2. Double-click opens a file as a tab with the default extension.
- FP-3. Dragging a file shows drop zones `Split right`, `Below`, or `tab`.
- FP-4. Right-click opens Open, Open to the Right, and Open Below.
- FP-5. The menu also offers OPEN WITH, Manage extensions, Open in IDE, Copy path, and Reveal in Files.
- FP-6. `lo <file>` in a worker shell opens the file in a new deck tab.
- FP-7. Terminal URL hover offers `Open in browser tab ↵`, `Open browser to the Right`, `Open browser Below`, and `Copy link`.
- FP-8. Image hover shows a preview card with name, dimensions, and size, and Space opens the image fullscreen.
- FP-9. Large-file limits and binary detection follow [../app_sdk/04-fs.md](../app_sdk/04-fs.md).

## Extensions

An extension is a `files`-kind app that declares the file types it opens.

- FP-10. One default extension opens on double-click.
- FP-11. Other matching extensions appear under Open With.
- FP-12. Extension settings sync across devices.
- FP-13. Community extensions can be installed locally through the CLI.

Built-ins:

| Extension | Types |
|---|---|
| Code editor | Source, config, data, and text files |
| Markdown viewer | `.md` by default |
| Image viewer | `.png .jpg .gif .webp .svg` |
| Audio player | `.wav .mp3 .flac .ogg` |
| Video player | `.mp4 .webm .mov` |
| Browser | Links and forwarded ports |

- FP-14. The audio player shows waveform and a 64-band mel spectrogram from 0–8 kHz.
- FP-15. The video player shows filmstrip, frame step, and speed.

## Code editor UX

- FP-16. Save writes to the worker.
- FP-17. An unsaved tab shows `●`.
- FP-18. If the worker file changed, a conflict bar offers `Reload` and `Keep mine`.

## Browser pane UX

- FP-19. The address bar shows route and target, such as `⇄ build-01 localhost:3000/peers`.
- FP-20. Requests go through the session's port forward per [../app_sdk/06-ports.md](../app_sdk/06-ports.md).

## Port forward UI

- FP-21. Detected listeners appear dimmed until enabled.
- FP-22. `+ Forward port…` pins a manual forward.
- FP-23. The local port field defaults to the remote port and accepts a remap.
- FP-24. A local-port conflict shows `conflict` and meta `local :8080 in use`, with the toggle disabled.
- FP-25. `Enable all` and `Disable all` buttons act on non-conflicting rows.
- FP-26. Enabled forwards return when the session reopens on any device.
- FP-27. Opening a localhost link forwards the port automatically when needed.
- FP-28. The session row shows `⇄ n` for enabled forwards, and the status bar shows `⇄ n ports`.
- FP-29. Forward states `live`, `off`, and `conflict` and their meaning are defined in [../app_sdk/06-ports.md](../app_sdk/06-ports.md).
- FP-30. On mobile, live ports open in the in-app browser, and long-press copies the URL.

## IDE access UX

- FP-31. Desktop IDEs connect to a worker over SSH through the Lattice tunnel, and the deck opens them through the `open` effect of [../app_sdk/08-effects.md](../app_sdk/08-effects.md).
- FP-32. First use asks `Allow SSH access to build-01?` with choices `Cancel` and `Enable & open in VS Code`.
- FP-33. Each worker shows the host alias `<worker>.lattice`.
- FP-34. Removing the device revokes the grant.
- FP-35. Entry points include file menus, session menus, and the worker panel.
- FP-36. The worker panel lists live IDE sessions, path, and origin device.
- FP-37. Mobile cannot run an IDE and offers `OPEN IN IDE ON DESKTOP`.
- FP-38. Fallbacks are `Copy URI` and `Copy ssh command`.
- FP-39. IDE targets are VS Code, Cursor, Zed, and JetBrains Gateway.

## Mobile

- FP-40. Long-press a file for Open as tab, Open as pane, OPEN WITH, or OPEN IN IDE ON DESKTOP.
- FP-41. Splits use swipeable pages.
- FP-42. File rows and sheets use at least 44px targets.

## Open questions

- TBD: where does `lo <file>` live?
- TBD: is UDP supported in the forward UI?
- TBD: which session owns a forward from another worker's pane?
- TBD: how does the deck install the SSH alias?
- TBD: what is the mobile-to-desktop handoff transport?
