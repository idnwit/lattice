# View tree

Status: draft
Owns: the viewer-facing rendering contract: tree shape, widgets, keys, text styling, reconciliation, rendering purity, and host-rendered native views whose bytes never enter WASM.

Abstract: a viewer renders state and environment into a declarative tree interpreted as native views. State syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), while input and intent travel per [../core/03-rpc.md](../core/03-rpc.md). Host views keep bytes outside WASM; surfaces follow [01-view-tree-surfaces.md](01-view-tree-surfaces.md); environment follows [10-focus-composition.md](10-focus-composition.md); trusted v1 needs no permission machinery.

```mermaid
flowchart LR
    input["state + env"] -- "render()" --> tree["ViewTree"] --> interp["deck interpreter"] --> native["native views"]
    tree -- "HostView{payload}" --> host["deck host decodes and renders natively"]
```

- VT-1: Viewers compose widgets; they never draw pixels or produce native handles.
- VT-2: A tree is flat data with stable keys and parent references, parents before children, children in list order.
- VT-3: Rendering is pure: no process, network, file, capability, or device effect occurs inside `render`, and identical inputs give identical trees.
- VT-4: The platform treats host-view payloads as opaque bytes whose schema the host-view kind defines.
- VT-5: Malformed trees and host-view payloads never crash the deck, and unsupported content fails closed.

## Tree shape

| Field | Meaning |
|---|---|
| `key` | Viewer-chosen stable identity, unique in the tree |
| `parent` | Key of the containing node |
| `widget` | Widget kind and properties |

- VT-6: Events name nodes by key.
- VT-7: Reusing a key for a different widget kind replaces that subtree.
- VT-24: A key is a UTF-8 string unique within one tree, with a bounded maximum byte length.
- VT-25: Exactly one root node exists per tree, encoded as the single node with a null parent reference.
- TBD: What is the exact maximum key length?

## Reconciliation

| Changed input | Host behavior |
|---|---|
| Same keys, parents, kinds, container props | Update properties in place |
| Key added | Create element |
| Key removed | Destroy element |
| Parent changed | Move or recreate element |
| Widget kind changed | Recreate element |
| Container props changed | Recreate affected container |

- VT-8: In-place updates preserve focus, selection, scroll, and text drafts where meaningful.
- VT-9: Viewers keep keys stable across small state changes and never key reorderable user content by list index.
- TBD: Which container properties force recreation for each layout widget?

## Widget vocabulary v0

| Widget | Purpose | Key properties |
|---|---|---|
| `Column` | Vertical layout | gap token step, grow behavior |
| `Row` | Horizontal layout | gap token step, grow behavior |
| `Text` | Styled single text block | text, tone |
| `Lines` | Monospace styled rows | runs, cursor |
| `Terminal` | Keyboard-taking terminal grid | rows, cursor |
| `Button` | Press action | label text, enabled flag |
| `Input` | One-line input that submits and clears | placeholder text, enabled flag |

- VT-10: Widget enums and input events append new variants only, and existing variant indexes never change.
- VT-11: Planned additions include list, table, markdown, diff, toggle, chart, image, media, and browser, none stable in v0.
- VT-26: The first demo requires only `Column`, `Row`, `Text`, `Button`, and `Input`; other kinds may remain unimplemented.
- VT-27: A deck that meets an unknown widget kind or unsupported vocabulary version fails closed with a placeholder subtree and never crashes.
- VT-28: The tree declares its vocabulary version, and the host rejects versions outside its accepted range before interpreting nodes.
- TBD: How is vocabulary version negotiated, and what exact placeholder does a deck show when it lacks a widget?

## Text runs, tones, and monospace cells

- VT-12: A run has text, a tone, optional background tone, and style flags `bold`, `dim`, `italic`, `underline`.
- VT-13: Tones are design-token roles, and `Rgb` applies only to data-derived terminal colors, never product colors.

| Glyph class | Cells |
|---|---:|
| Private Use Area prompt glyph from bundled font | 1 |
| Wide glyph, including CJK and emoji | 2 |
| Other non-ASCII glyph | 1 |
| Combining mark | Stays with base glyph |

- VT-14: Monospace rows keep this grid, matching terminal-grid rendering rather than proportional text.
- TBD: Which exact Unicode width tables and emoji sequences apply?

## Host views

- VT-15: The viewer emits serializable data only and never receives native handles, file descriptors, browser objects, or media frames.
- VT-16: Host views compose inside the normal tree, and their input events travel through the typed input-event contract.
- VT-17: Stable keys preserve host-view state where meaningful, and a payload change may reset media position, browser navigation, or preview zoom.
- VT-18: Host-internal state is ephemeral, and a payload naming another instance or project is invalid.
- VT-19: Loading shows a loading state, and a missing or oversized file shows a recoverable error.

| View form | Input | Host behavior |
|---|---|---|
| `View::image(FileRef)` | Project file reference | Fetch and render image bytes |
| `View::media(FileRef, kind)` | Project file reference and media kind | Fetch and render audio or video |
| `View::web_file(FileRef)` | Project file reference | Render file content in a web preview |
| `View::browser(port, path)` | `Port::Named`, `Port::Detected`, or `Port::Fwd` | Render the page through the deck proxy |

- VT-20: `FileRef` follows the current file version, and the host reloads when the etag changes.
- VT-21: The browser page keeps a real localhost origin where supported, and storage never crosses views, workers, or instances.
- VT-22: The platform injects no secrets into browser paths, and an app that spawns an authenticated service owns its tokens itself, which a runner may generate in app code.
- TBD: Which formats and byte limits apply, what browser controls exist, and which host-view state survives reconciliation?

## Viewer memory

- VT-23: A viewer may hold transient UI memory outside the tree; it never synchronizes, never becomes shared truth, and dies with the viewer instance.
- TBD: What viewer UI state API exists, and how does render access wall-clock time when pure WASM has no clock import?

## Open questions

- TBD: What is the exact serialized `ViewTree` schema and host-view envelope, and how large may one tree be?
- TBD: How are accessibility labels and roles expressed for widgets and host views?
- TBD: How does a viewer request focus, selection, or scroll restoration, and are layout constraints widget properties or a separate type?
- TBD: Which host views are interactive, what events do they emit, and can they be captured, copied, printed, or opened externally?
- TBD: What resource limits apply to concurrent browser and media views, and can apps customize loading and error rendering?
