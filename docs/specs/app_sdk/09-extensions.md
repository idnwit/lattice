# Extensions

Status: draft
Owns: the registry of deck-chrome extension points, their shape constraints, and how apps declare contributions in the manifest.

Abstract: an extension point is a region of deck chrome — tray, status bar — where an app instance holds persistent UI presence, rendered as a view-tree fragment the instance contributes. State arrives per [../core/04-sync-protocol.md](../core/04-sync-protocol.md) and input events flow back per [02-input-events.md](02-input-events.md), both unchanged; rendering reuses [01-view-tree.md](01-view-tree.md) in full. This spec owns only the point registry, shape constraints, and manifest declaration, and v1 serves built-in trusted apps only.

```mermaid
flowchart LR
    state["synced state"] -- "render()" --> tree["instance ViewTree"]
    tree -- "subtree at reserved key" --> frag["extension fragment"]
    frag --> chrome["deck chrome extension area"]
    tree -- "remaining nodes" --> main["main UI surface"]
    chrome -- "typed input events" --> viewer["viewer (input-events contract)"]
```

## Model

- EX-1: An extension fragment is a subtree of the instance's ordinary view tree, rooted at a reserved key.
- EX-2: The reserved key for a point is `@ext/<point>`, a direct child of the tree root.
- EX-3: Nodes under an `@ext/` key never render in the main UI surface; the deck renders them in the matching chrome area.
- EX-4: A fragment absent from the tree means the instance shows nothing at that point, and removing the subtree removes the presence.
- EX-5: Reconciliation, key stability, and rendering purity follow the view-tree contract unchanged.
- EX-6: Events from extension fragments are ordinary input events keyed by node key; no extension-specific event kind exists.
- EX-7: A deck lacking a chrome area for a point silently drops fragments for that point; the viewer never learns which areas exist.

## Extension points v1

| Point | Area | Fragment shape |
|---|---|---|
| `statusbar` | Compact item in worker or session chrome | One root node; only `Text`, `Button`, `Row` widgets below it |
| `tray` | System tray icon with menu | Icon `Text` root plus a menu: a flat list of `Button` nodes, `Press` activation only |

- EX-8: v1 defines exactly two extension points: `statusbar` and `tray`.
- EX-9: A `statusbar` fragment holds at most `MAX_STATUSBAR_DEPTH` levels of nesting; compact presence, never a layout.
- EX-10: A `tray` fragment's menu is a flat list; nested submenus do not exist in v1.
- EX-11: `Terminal`, `Input`, and host views are forbidden inside every extension fragment in v1.
- EX-12: A fragment violating its point's shape constraints renders as the point's empty state, never as a best-effort fallback.
- EX-13: Text sizing, tone, and spacing inside chrome areas are deck-chrome decisions; fragments carry content, not chrome layout.

## Manifest declaration

- EX-14: An app declares contributions statically in its manifest as `[[extensions]]` entries with a `point` field.
- EX-15: Runtime registration of extension points or contributions does not exist; the manifest is the whole declaration.
- EX-16: A manifest entry for an unknown point is a manifest error, and the app fails validation.
- EX-17: One instance may contribute at most one fragment per point.
- EX-18: v1 restricts extension contributions to built-in trusted apps; no permission or sandboxing machinery exists.

```toml
[[extensions]]
point = "tray"

[[extensions]]
point = "statusbar"
```

## Lifecycle

- EX-19: Extension presence lives and dies with the instance; terminating the instance removes all its fragments.
- EX-20: While the worker link is unusable, extension presence follows the same offline rules as the main UI.
- EX-21: Fragment state is shared state; it syncs, trims, and bounds exactly as the rest of the instance tree.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STATUSBAR_DEPTH` | Deepest widget nesting in a statusbar fragment | code const |
| `MAX_TRAY_MENU_ITEMS` | Largest accepted flat tray menu | code const |

## Open questions

- TBD: which further extension points exist — dock tile or badge, menu bar item, notifications area, lock-screen or watch surfaces?
- TBD: how do multiple instances of one app share one point — one item per instance, or one merged item per app?
- TBD: how are items ordered when multiple apps contribute to the same point, and may the user reorder or hide them?
- TBD: may a tray icon express attention state such as a badge count or alert tone, and who owns that vocabulary?
- TBD: do extensions participate in focus, or are they activation-only surfaces?
- TBD: what happens to fragments when a session moves between decks with different chrome capabilities?
