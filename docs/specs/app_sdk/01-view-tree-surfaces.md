# View tree surfaces

Status: draft
Owns: the registry of UI surfaces an app instance may render into and the partition of its view tree among them.

Abstract: a surface is a placement-independent region rendering part of one instance tree. Tree position assigns every node to exactly one surface. v1 defines main, `tools`, `workerpanel`, `statusbar`, and `tray`, with focus-based visibility per [10-focus-composition.md](10-focus-composition.md).

```mermaid
flowchart TB
    root["instance view tree root"]
    root --> mainnodes["ordinary nodes"] --> main["main surface"] --> panes["workspace pane placements"]
    root --> tools["@ext/tools subtree"] --> toolsarea["tools panel"]
    root --> wp["@ext/workerpanel subtree"] --> wparea["worker panel"]
    root --> sb["@ext/statusbar subtree"] --> sbarea["deck status bar"]
    root --> tray["@ext/tray subtree"] --> trayarea["system tray"]
```

## Surface registry

| Surface | Tree nodes | Rendered in |
|---|---|---|
| main | Outside every direct `@ext/` root | Zero or more workspace pane placements |
| `tools` | Subtree rooted at direct child `@ext/tools` | Tools panel |
| `workerpanel` | Subtree rooted at direct child `@ext/workerpanel` | Worker panel |
| `statusbar` | Subtree rooted at direct child `@ext/statusbar` | Deck status bar |
| `tray` | Subtree rooted at direct child `@ext/tray` | System tray |

- SF-1: Direct root child keys beginning `@ext/` are reserved for extension surfaces.
- SF-2: Every node outside reserved roots belongs to the main surface.
- SF-3: Surface membership is structural and never depends on widget kind.
- SF-4: A main surface may have zero, one, or several workspace pane placements.
- SF-5: Every placement of one main surface on one deck renders the same instance tree.
- SF-6: An extension surface renders independently of main-surface placement.
- SF-7: An unknown `@ext/` surface renders nowhere and never appears in the main surface.
- SF-8: v1 defines exactly four extension surface names: `tools`, `workerpanel`, `statusbar`, and `tray`.
- SF-9: Apps cannot invent surface names; adding one requires a revision of this registry.
- SF-10: Surface location is orthogonal to instance mode.

## Placement model

- SF-11: Surface existence is a fact of the instance tree, independent of whether any placement is visible.
- SF-12: Workspace placement manipulation never changes surface membership.
- SF-13: Every deck applies the same surface partition rules, while deck-local focus may change extension visibility and content.
- SF-14: Per-device visibility, focus, scroll position, and active placement never belong to the surface registry.
- SF-15: Main-surface placements are explicit workspace state and are never created by extension visibility rules.
- SF-16: v1 composes extension surfaces for one composition-selected worker at a time.

## Open questions

- TBD: which further extension surfaces exist — dock badge, menu bar item, notifications area, lock-screen, or watch surfaces?
- TBD: does the tray later aggregate inactive workers?
- TBD: does one main surface permit different per-placement viewport, selection, or filter state?
- TBD: are surface names versioned independently of the view-tree widget vocabulary?
