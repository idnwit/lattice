# Extensions

Status: draft
Owns: deck-chrome extension point shape constraints and how apps declare contributions in the manifest.

Abstract: an extension point is an extension surface rendered in deck chrome, such as the tools panel or status bar. State arrives per [../core/04-sync-protocol.md](../core/04-sync-protocol.md), input events flow back per [02-input-events.md](02-input-events.md), and rendering reuses [01-view-tree.md](01-view-tree.md). Surface names and tree partition follow [01-view-tree-surfaces.md](01-view-tree-surfaces.md); this spec owns fragment shapes, manifest declaration, and lifecycle.

```mermaid
flowchart LR
    state["synced state + env"] -- "render()" --> tree["instance ViewTree"]
    tree -- "extension subtree" --> frag["extension fragment"]
    frag --> chrome["deck chrome extension area"]
    tree -- "main-surface nodes" --> main["main UI surface"]
    chrome -- "typed input events" --> viewer["viewer"]
```

## Model

- EX-1: An extension fragment is the subtree assigned to an extension surface by the surface registry.
- EX-2: A fragment absent from the tree means the instance shows nothing at that point.
- EX-3: Removing a fragment subtree removes the presence at that point.
- EX-4: Reconciliation, key stability, and rendering purity follow the view-tree contract unchanged.
- EX-5: Events from extension fragments are ordinary input events keyed by node key.
- EX-6: A deck lacking a chrome area for a point silently drops fragments for that point.
- EX-7: The viewer never learns which chrome areas exist.
- EX-8: Extension contributions are ordinary view-tree nodes, and no separate action or command contribution type exists.
- EX-9: User-invoked extension behavior begins as an input event on a visible node.

## Extension point shapes v1

| Point | Area | Fragment shape |
|---|---|---|
| `tools` | Compact section in tools panel | One root node; only `Column`, `Row`, `Text`, `Button` widgets below it |
| `workerpanel` | Compact section in worker panel | One root node; only `Column`, `Row`, `Text`, `Button` widgets below it |
| `statusbar` | Compact item in deck status bar | One root node; only `Text`, `Button`, `Row` widgets below it |
| `tray` | System tray icon with menu | One root `Column`; first child `Text` icon, remaining direct children `Button` |

- EX-10: A `statusbar` fragment holds at most `MAX_STATUSBAR_DEPTH` levels of nesting.
- EX-11: A `tools` or `workerpanel` fragment holds at most `MAX_PANEL_DEPTH` levels of nesting.
- EX-12: A `tray` fragment's menu is the direct `Button` children after its icon, capped at `MAX_TRAY_MENU_ITEMS`, with no nested submenus.
- EX-13: `Terminal`, `Input`, and host views are forbidden inside every extension fragment in v1.
- EX-14: A fragment violating its point's shape constraints renders nothing.
- EX-15: Text sizing, tone, and spacing inside chrome areas are deck-chrome decisions.
- EX-16: Fragments carry content, never chrome layout.
- EX-34: v1 enforces only the structural rules of the shape table, EX-12, and EX-13, and no numeric bound of the constants table.

## Manifest declaration

- EX-17: An app declares contributions statically in its manifest as `[[extensions]]` entries with a `point` field.
- EX-18: Runtime registration of extension points or contributions does not exist.
- EX-19: A manifest entry for an unknown point is a manifest error, and the app fails validation.
- EX-20: One instance may contribute at most one fragment per point.
- EX-21: `point = "x"` authorizes exactly one direct root child named `@ext/x`.
- EX-22: An extension subtree without a matching manifest declaration renders nowhere.
- EX-23: Duplicate `[[extensions]]` entries for one point are a manifest error.
- EX-24: The deck validates declaration and fragment shape before rendering chrome.
- EX-25: v1 restricts extension contributions to built-in trusted apps.
- EX-26: A manifest with `runner = "none"` and any `[[extensions]]` entry is invalid.
- EX-35: Several instances of one app at one point show one item per instance.
- EX-36: Items at one point order ascending by application id, then by instance id, byte-wise.
- EX-37: v1 offers no user reordering of extension items.

```toml
[[extensions]]
point = "tools"

[[extensions]]
point = "workerpanel"
```

## Lifecycle

- EX-27: Extension presence lives and dies with the instance.
- EX-28: Terminating the instance removes all its fragments.
- EX-29: While the worker link is unusable, extension presence follows the offline rules of the main UI.
- EX-30: Fragment state is shared state and follows the sync rules of the instance tree.
- EX-31: The deck discovers and evaluates fragments through [11-instance-directory.md](11-instance-directory.md), even when the main surface has no placement.
- EX-32: Focus eligibility per [10-focus-composition.md](10-focus-composition.md) may hide a live fragment without changing its instance lifecycle.
- EX-33: Extension fragments are activation-only in v1: activation is pointer, touch, or assistive-technology press, and fragments never hold keyboard focus.

## Constants

| Constant | Meaning | Value |
|---|---|---|
| `MAX_STATUSBAR_DEPTH` | Deepest widget nesting in a statusbar fragment | code const |
| `MAX_PANEL_DEPTH` | Deepest widget nesting in a tools or workerpanel fragment | code const |
| `MAX_TRAY_MENU_ITEMS` | Largest accepted flat tray menu | code const |

## Open questions

- TBD: may the user hide extension items?
- TBD: may a tray icon express attention state such as a badge count or alert tone, and who owns that vocabulary?
- TBD: what happens to fragments when a session moves between decks with different chrome capabilities?
- TBD: what numeric values do `MAX_STATUSBAR_DEPTH`, `MAX_PANEL_DEPTH`, and `MAX_TRAY_MENU_ITEMS` take? Until then EX-34 applies.
- TBD: should a later version add keyboard focus and activation for extension fragments (deferred post-v1)?
