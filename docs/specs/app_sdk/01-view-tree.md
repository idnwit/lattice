# View tree

Status: draft
Owns: the viewer-facing rendering contract: tree shape, widgets, keys, text styling, rendering purity, and host-rendered native views whose bytes never enter WASM.

Abstract: a viewer renders state and environment into a declarative tree interpreted as native views. State syncs per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), while input and intent travel per [../core/03-rpc.md](../core/03-rpc.md). Serialization, bounds, versioning, and the reconciliation algorithm follow [01-view-tree-encoding.md](01-view-tree-encoding.md); surfaces follow [01-view-tree-surfaces.md](01-view-tree-surfaces.md); environment follows [10-focus-composition.md](10-focus-composition.md). Host views keep bytes outside WASM, and host capabilities require manifest-declared permissions per [15-wasm-runtime-capabilities.md](15-wasm-runtime-capabilities.md).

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
- VT-24: A key is a UTF-8 string unique within one tree, bounded by `MAX_NODE_KEY_BYTES` of [01-view-tree-encoding.md](01-view-tree-encoding.md).
- VT-25: Exactly one root node exists per tree, encoded as the single node with an absent parent reference.

## Reconciliation

The exact shape-diff algorithm and its action table live in [01-view-tree-encoding.md](01-view-tree-encoding.md).

- VT-7: Reusing a key for a different widget kind replaces that subtree.
- VT-8: In-place updates preserve focus, selection, scroll, and text drafts where meaningful.
- VT-9: Viewers keep keys stable across small state changes and never key reorderable user content by list index.

## Widget vocabulary v0

| Widget | Purpose | Key properties |
|---|---|---|
| `Column` | Vertical layout | gap token step, grow behavior |
| `Row` | Horizontal layout | gap token step, grow behavior |
| `Text` | Styled single text block | text, tone |
| `Button` | Press action | label text, enabled flag |
| `Input` | One-line input that submits and clears | placeholder text, enabled flag |

- VT-10: Widget enums and input events append new variants only, and existing variant indexes never change.
- VT-11: Planned additions include list, table, markdown, diff, toggle, chart, image, media, and browser, none serialized in v0.
- VT-26: The v0 serialized schema covers exactly `Column`, `Row`, `Text`, `Button`, and `Input` per [01-view-tree-encoding.md](01-view-tree-encoding.md).
- VT-27: Version declaration, acceptance ranges, and fail-closed behavior follow [01-view-tree-encoding.md](01-view-tree-encoding.md).

## Widget vocabulary v1

Vocabulary v1 appends `Lines`, `Terminal`, and `HostView`; exact schemas, monospace cell model, rendering, input, and bounds live in [01-view-tree-v1.md](01-view-tree-v1.md).

| Widget | Purpose | Key properties |
|---|---|---|
| `Lines` | Monospace styled rows | line runs |
| `Terminal` | Focusable monospace terminal grid | geometry, line runs, cursor, font size |
| `HostView` | Native host-rendered view | host-view envelope |
| `TerminalView` | `Terminal` with scroll position and selection | scrolled rows, new rows, selection |
| `TreeRow` | Interactive file-tree row | label, depth, kind, selected, dirty, enabled |

`TreeRow` schema, bounds, surface rules, and input behavior live in [01-view-tree-tree-row.md](01-view-tree-tree-row.md), and those of `TerminalView` in [01-view-tree-terminal-view.md](01-view-tree-terminal-view.md).
Vocabulary v1 composes the v0 schema append-only, and v0 trees and packages remain valid unchanged.

## Text runs, tones, and monospace cells (v1 vocabulary)

Exact v1 run, tone, glyph-width, and cell rules live in [01-view-tree-v1.md](01-view-tree-v1.md).

- VT-12: A run has text, a tone, optional background tone, and style flags `bold`, `dim`, `italic`, `underline`.
- VT-13: Tones are design-token roles, and `Rgb` applies only to data-derived terminal colors, never product colors.
- VT-14: Monospace rows keep the grid of the monospace cell model, not proportional text.

## Host views (v1 vocabulary)

The host-view envelope and its v1 bounds live in [01-view-tree-v1.md](01-view-tree-v1.md).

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
- TBD: Which host-view formats and kind payload schemas apply, and what browser controls exist?

## Viewer attachment

- VT-29: One deck creates at most one viewer component instance for one app instance, independent of how many placements display its main surface on that deck.
- VT-30: All main-surface placements of one app instance on one deck render output of the same viewer component instance.
- VT-31: The reconciliation baseline belongs to that viewer component instance.
- VT-32: Input events from a focused placement of one app instance route to its viewer component instance on that deck, keyed by target node.

## Viewer memory

- VT-23: A viewer may hold transient UI memory outside the tree; it never synchronizes, never becomes shared truth, and dies with the viewer instance.
- TBD: What viewer UI state API exists, and how does render access wall-clock time when pure WASM has no clock import?

## Open questions

- TBD: How are accessibility labels and roles expressed for widgets and host views?
- TBD: How does a viewer request focus, selection, or scroll restoration, and are layout constraints widget properties or a separate type?
- TBD: Which host views are interactive, what events do they emit, and can they be captured, copied, printed, or opened externally?
- TBD: What resource limits apply to concurrent browser and media views, and can apps customize loading and error rendering?
