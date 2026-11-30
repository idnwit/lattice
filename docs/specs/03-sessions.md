# 03 — Sessions, tabs, panes

Status: draft
Owns: session model, layout, persistence, pane types.

## Summary

A session is a named, persistent set of tabs inside one project on one worker (12-projects.md). It survives deck disconnects.
Layout syncs between the user's devices (user Doc, E2E), so a session reopens identically on any device.

## Model

```
Worker 1─* Project 1─* Session 1─* Tab 1─1 SplitTree *─ Pane
Project 1─* AppInstance (project-level, no session: the files instance)
Session 1─* AppInstance 0─* Process
Pane    *─1 AppInstance
```

The port list belongs to the project, not the session; enabled ports are per deck (04-ports.md; D60).

## Behavior

1. `+ Session` (`⌘T`) creates a session in the selected project of the selected worker. TBD: how is the project picked when none is selected?
2. A tab holds a split tree. Split right `⌘D`, split down `⌘⇧D`. Close pane `⌘W`.
3. A pane may target a different worker than its session ("Split onto worker gpu-02…"). TBD: confirm ownership rules for such panes. Which project binds its instance, since a project lives on one worker?
4. A pane shows the viewer of one app instance. Common: `terminal` (shell), `coding_agent`, browser, file viewer. See [architecture/06-apps.md](../architecture/06-apps.md).
5. Pane id is `<tab>.<pane>` (`1.2`), shown in its header.
6. PTYs live on the worker. Closing a deck never kills them.
7. A shell that exits (`exit`, `Ctrl-D`, crash) closes its pane at once, with no confirmation. TBD: the canvas shows `exited 1 · 12m ago` in the session row; drop it, or keep a short notice?
8. `Kill session` is destructive and needs confirmation.
9. Tab and session glyph = state of the busiest pane (see design-system tokens.md › State).
10. CLI: `lattice session <name>` attaches from the worker shell. Dropped (D53): the `lattice` CLI has only `add-deck` and `config`.
11. The `+` new-tab menu lists the installed apps. Picking one sends `create` and opens a new tab with that instance. No params form in v1. M1 PoC apps: `Echo`, `Terminal`.
12. Split right and split down open an empty pane with an app picker (the same list as `+`). Nothing is created until the user picks an app. Closing an empty pane needs no confirmation.
13. Closing a pane by the user asks for confirmation: the instance stops and its history is deleted.
14. After confirmation the deck sends `close{iid}`. The pane shows `closing` until every process has exited and the instance is deleted. Then the pane goes away.
15. Right-click on a tab opens a context menu with `Force kill`. It sends `kill{iid}` for the instances of that tab. TBD: design canvas and simulator update (design-change.md), and its key chord?
16. An instance whose phase is `failed` (for example, its spawn failed) keeps its pane. The deck never closes it by itself (06-apps.md, Instances rules 10, 11).
17. The pane of a `failed` instance shows the error glyph and `instance.failed` in its header, and `<App> failed` in its body. Its tab shows the error glyph.
18. Only the user closes the pane of a `failed` instance, as in rules 13 and 14.
19. While the link is `stalled`, panes keep their viewers and accept input. The input arrives in order once the link recovers (02-connectivity.md, FR8). TBD: does the pane header show `stalled`, or only the rail and the status bar (design-change.md)?

## Mobile

- The deck shows one region at a time: left panel, workspace, or right panel. A switcher picks the region and hides itself after use. On desktop the panels toggle beside the workspace instead.
- Splits become swipeable pages (`pane 1/3`).

## M1 PoC deck

The first deck build shows only the workspace: tabs, splits, the `+` menu, and a status line for the local worker link. No sessions list, no left or right panel content. Layout and components come from `lattice-deck-ui` (05-deck.md).
TBD: design canvas and simulator update for the app picker and the mobile region switcher (design-change.md).
- Sessions drawer groups sessions by worker, then by project (12-projects.md › UI). TBD: design canvas and simulator update (design-change.md).

## Attach and probe (CLI)

Removed in M2.9 (D53): the deck is GUI-only, and the `lattice` CLI has only `add-deck` and `config`. M1 shipped them (ROADMAP M1.7, M1.8).

## Data

| Session field | Example |
|---|---|
| name | `api-server` |
| worker | `build-01` |
| project | `prj` of its project (12-projects.md) |
| tabs | ordered list with split trees |
| subtitle | `zsh · cargo · vite`, `claude-code needs approval` |

## Open questions

- TBD: max panes per tab?
- TBD: scrollback size and whether it persists across worker restart.
- TBD: one instance viewed from two decks — shared cursor, resize policy (smallest wins?).
