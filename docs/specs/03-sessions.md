# 03 — Sessions, tabs, panes

Status: draft
Owns: session model, layout, persistence, pane types.

## Summary

A session is a named, persistent workspace on one worker. It survives deck disconnects.
Sessions, tabs, panes and layouts live on the worker (proposed). Every deck is a remote view of them, so a session looks the same on any device.

## Model

```
Worker 1─* Workspace 1─* Session 1─* Tab 1─1 SplitTree *─ Pane   (pane = layout slot)
Session 1─* PortForward
Session 1─* AppInstance 0─* Process
Pane    *─1 AppInstance
```

## Behavior

1. `+ Session` (`⌘T`) creates a session on the selected worker: the active worker (01-pairing.md, UI rules 9–12). Sessions, tabs and panes belong to their worker and live on it, in `worker/workspaces` (proposed). A switch of the active worker changes only which worker's sessions show (rule 34; 01-pairing.md, UI rule 13).
2. A tab holds a split tree. Split right `⌘D`, split down `⌘⇧D`. Close pane `⌘W`.
3. A pane belongs to a tab on one worker (proposed).
4. A pane shows the viewer of one app instance. Common: `terminal` (shell), `coding_agent`, browser, file viewer. See [architecture/06-apps.md](../architecture/06-apps.md).
5. Pane id is `<tab>.<pane>` (`1.2`), shown in its header.
6. PTYs live on the worker. Closing a deck never kills them.
7. A shell that exits (`exit`, `Ctrl-D`, crash) closes its pane at once, with no confirmation. TBD: the canvas shows `exited 1 · 12m ago` in the session row; drop it, or keep a short notice?
8. `Kill session` is destructive and needs confirmation.
9. Tab and session glyph = state of the busiest pane (see design-system tokens.md › State).
10. CLI: `lattice session <name>` attaches from the worker shell. Dropped (D53): the `lattice` CLI has only `pair` and `config` (D66).
11. The `+` new-tab menu lists the installed apps. Picking one sends `create` and opens a new tab with that instance. No params form in v1. M1 PoC apps: `Echo`, `Terminal`.
12. Split right and split down open an empty pane with an app picker (the same list as `+`). Nothing is created until the user picks an app. Closing an empty pane needs no confirmation. The empty pane shows the idle ring and `empty` in its header, and the list under `Open in this pane`. On mobile, `+` in the pane switcher opens an `Add pane` sheet with the same list.
13. Closing a pane by the user asks for confirmation: the instance stops and its history is deleted. The question is an inline card in the pane: `Close` (danger, `↵`) and `Cancel` (`esc`). A tab close asks once for all its panes. Canvas artboard: "Close pane · confirmation".
14. After confirmation the deck sends `close{iid}`. The pane shows `closing` until every process has exited and the instance is deleted. Then the pane goes away.
15. Right-click on a tab opens a context menu with `Force kill`. It sends `kill{iid}` for the instances of that tab. It is the last item, after a separator, styled destructive (design-system components.md › Context menu). `⌘⇧W` force-kills the focused tab. On mobile, a long-press on the tab opens the same items in a sheet. It asks no confirmation. The tab's panes show `closing`, then go away as in rule 14.
16. An instance whose phase is `failed` (for example, its spawn failed) keeps its pane. The deck never closes it by itself (06-apps.md, Instances rules 10, 11).
17. The pane of a `failed` instance shows the error glyph and `instance.failed` in its header, and `<App> failed` in its body. Its tab shows the error glyph.
18. Only the user closes the pane of a `failed` instance, as in rules 13 and 14.
19. While the link is `stalled`, panes keep their viewers and accept input. The input arrives in order once the link recovers (02-connectivity.md, FR8). TBD: does the pane header show `stalled`, or only the rail and the status bar (design-change.md)?

### Reattach

A restarted deck shows the instances still running on its worker ([D59](../architecture/decisions.md)).

20. When a link to the worker comes up, the deck reads the first `worker/apps` state it gets. Each listed instance that no pane shows opens in a new tab.
21. Reattached tabs open in `iid` order, the creation order: the worker assigns ascending `iid`s. Each tab is named after its app, as from the `+` menu.
22. Reattach runs on every link-up of each connected worker, reconnects included, in the background. A switch of the active worker does not run it. An instance already shown never gets a second tab: one this deck created, one closing, or one reattached before. A create whose result names an instance a pane already shows drops its own pane and focuses that one.
23. Reattach skips an instance in phase `closing`. A `failed` instance opens marked failed (rules 16–18).
24. A reattached pane is a live pane: it closes as in rules 13 and 14, and its shell's exit closes it (rule 7).
25. Reattach keeps the active tab. On an empty workspace the first reattached tab is active.
26. Reattach skips an instance whose package the deck does not hold. TBD: open it with the viewer of the deck's package for the same app id?

TBD: with tabs on the worker (Remote view), does the worker run reattach into `worker/workspaces` once, instead of each deck?

UI: canvas artboard "Reattach". In the simulator, Machines › Decks › `Restart` restarts a deck with no saved layout.

### Remote view (proposed)

The worker owns the shared UI state; the deck shows it (architecture/02-sync.md › Shared UI state).

27. A deck reads sessions, tabs, panes (instance ids, positions, splits) and layouts from the worker's `worker/workspaces` stream. Every deck linked to that worker shows the same ones.
28. A deck changes them only by an action to the worker. The change shows once it returns in the stream.
29. A deck keeps only device-local state: focused pane, scroll, window size, and its active worker.
30. A deck with no link to the worker refuses edits. It shows a message and queues nothing. TBD: the message text and its place (design-change.md)?
31. A `latticed` restart keeps the shared UI state (architecture/04-worker.md, Principle rule 2).
32. The tree is one hierarchy per worker: worker → workspace → session → tab → slot. Each tab's layout belongs to exactly one worker.
33. The worker manages its tree: create, rename, close, reorder. The deck shows a change only after the worker confirms it (rule 28).
34. The deck keeps the `worker/workspaces` stream of every connected worker subscribed, not only the active worker's. A switch changes only which tree shows: no resubscribe, no reload, no reattach.
35. A stalled or offline worker keeps its last tree on the deck, marked stalled. Its actions are refused with `deck.offline` (rule 30; 02-connectivity.md › Worker status; proposed). TBD: how does the deck mark a stalled tree (design-change.md)?
36. The deck keeps a viewer, subscribed to `inst/<iid>/state`, for every tab of every connected worker, shown or hidden.
37. A workspace is a list of sessions. It stands for one folder on the worker (proposed).
38. A shell created in a session of a workspace starts in that workspace's folder (proposed). TBD: field name and path rules?

TBD: memory threshold and freeze order? A later optimisation: under memory pressure the deck freezes the least recently used tabs, like a browser. A frozen tab resubscribes with a snapshot when it shows again.

## Mobile

- The deck shows one region at a time: left panel, workspace, or right panel. A switcher picks the region and hides itself after use. On desktop the panels toggle beside the workspace instead.
- `☰` in the app bar opens the switcher: a bottom sheet headed `Show`, one 44px row per region (`Sessions`, `Workspace`, `Tools`). A backdrop tap closes it.
- A panel region has a bar with `‹` (back to the workspace), its name, and `☰`. The tools button in the workspace bar opens the right panel directly. Canvas artboard: "Mobile — Region switcher".
- Splits become swipeable pages (`pane 1/3`).
- Sessions drawer groups sessions by worker.

## M1 PoC deck

The first deck build shows only the workspace: tabs, splits, the `+` menu, and a status line for the local worker link. No sessions list, no left or right panel content. Layout and components come from `lattice-deck-ui` (05-deck.md).

## Attach and probe (CLI)

Removed in M2.9 (D53): the deck is GUI-only, and the `lattice` CLI has only `pair` and `config` (D66). M1 shipped them (ROADMAP M1.7, M1.8).

## Data

| Session field | Example |
|---|---|
| name | `api-server` |
| worker | `build-01`. The session lives on it, in `worker/workspaces` (proposed) |
| tabs | ordered list with split trees |
| ports | see 04 |
| subtitle | `zsh · cargo · vite`, `claude-code needs approval` |

## Open questions

- TBD: max panes per tab?
- TBD: scrollback size and whether it persists across worker restart.
- TBD: one instance viewed from two decks — shared cursor, resize policy (smallest wins?).
