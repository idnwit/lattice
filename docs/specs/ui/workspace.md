# 02 — Workspace

Status: draft
Owns: sessions, tabs, panes, splits, workspace state, reattach, and mobile workspace behavior.

Canonical chords live in [keyboard.md](keyboard.md).

## Design

A workspace is the shared worker-owned navigation tree rendered locally.

```text
workspace
└─ session
   └─ tab
      └─ layout
         └─ pane → app instance
```

| Principle | Contract |
|---|---|
| Worker-owned | Decks act only through tree actions |
| Confirmed render | No optimistic shared-state mutation |
| Instance binding | Pane lifecycle follows its instance |
| Recovery | Missing running instances become visible once |
| Mobile | Splits become swipeable pane pages |

## Details

### Hierarchy

Each worker owns one tree:

```text
worker → workspace → session → tab → pane
```

- A workspace stands for one worker folder (proposed).
- A session holds tabs, port forwards, and agents.
- A tab holds a split tree of panes.
- A pane shows one app instance.
- A pane id is `<tab>.<pane>` (`1.2`) and appears in its header.
- A pane belongs to one worker. Layouts never span workers.
- PTYs live on the worker. Closing the deck never kills them.
- A shell created in a workspace session starts in that folder (proposed).

### Creating content

- `+ Session` creates a session on the active worker.
- `+` in the tab bar opens the new-tab menu.
- The menu lists installed apps. It also offers `Terminal`, `Browser`, `Agent`, and `Open file…`.
- `+` in a pane switcher opens an app picker.
- Choosing an app sends `create` and opens a pane or tab.
- An empty pane shows the idle ring, `empty`, and `Open in this pane`.
- Closing an empty pane needs no confirmation.

### Pane actions

- Split right and split down create empty panes with app pickers.
- Focus moves between panes.
- Closing a pane asks for confirmation.
- The inline card offers `Close` and `Cancel`.
- A tab close asks once for all its panes.
- After confirmation, the pane shows `closing` until deletion finishes.
- A tab context menu offers `Force kill` last, after a separator.
- Force kill sends kill for the tab's instances. It asks no confirmation.
- `Kill session` is destructive and needs confirmation.
- On mobile, a long-press on a tab opens the same actions in a sheet.

### Pane and instance states

| State | Presentation |
|---|---|
| running | Normal pane with live viewer |
| empty | Idle ring, `empty`, app picker |
| closing | `closing` until processes exit and instance deletes |
| failed | Error glyph, `instance.failed`, `<App> failed` |
| exited shell | Pane closes at once, with no confirmation |
| stalled worker | Last tree stays visible and marked |
| offline worker | Last tree stays visible; edits are refused |

A failed instance keeps its pane. Its tab also shows the error glyph. Only the user closes it.

TBD: should a recently exited shell leave a short session-row notice?

### Reattach

When a worker link comes up, the deck reads `worker/apps`.

- Each listed instance that no pane shows opens in a new tab.
- Tabs open in `iid` order and use the app name.
- Reattach runs on every link-up, including reconnects.
- It skips instances already shown, closing, or missing a compatible package.
- A failed instance reattaches marked failed.
- On an empty workspace, the first reattached tab becomes active.
- The active tab stays active when possible.

TBD: should the worker run reattach once into `worker/workspaces` instead of each deck?
TBD: open a missing-package instance with the deck's viewer for the same app id?

### Remote view (proposed)

- Sessions, tabs, panes, and layouts live on the worker.
- Every deck linked to that worker sees the same tree.
- The deck changes the tree only through worker actions.
- A change appears after the worker confirms it.
- The deck keeps only focused pane, scroll, window size, and active worker.
- Every connected worker keeps its stream and viewers subscribed.
- Switching workers hides one tree and shows another. Nothing reloads.

With no link, the deck refuses edits. It shows a message and queues nothing.

TBD: exact offline-edit message and placement.
TBD: exact stalled-tree marker.
TBD: does a stalled worker accept tree actions or refuse them?

### Session rows

A session row shows:

- State glyph for its busiest pane.
- Session name.
- Enabled port count as `⇄ n`.
- Tab count.
- Agents nested below with their own state and activity.

Session subtitles can include process names and agent state.
Example: `zsh · cargo · vite` or `claude-code needs approval`.

TBD: workspace folder field name and path rules.
TBD: max panes per tab. TBD: scrollback size and restart persistence.
TBD: memory threshold and freeze order for least recently used tabs.
TBD: shared cursor and resize policy when two decks view one instance.

### Mobile workspace

- Splits become swipeable pages. The switcher shows `pane 1/3`.
- `+` in the pane switcher opens an `Add pane` sheet.
- A long-press on a tab opens tab actions in a sheet.
- `Force kill` is last and uses danger styling.
- Sessions are grouped by worker in the drawer.
- Files can open as tabs or as panes in the current tab.
- The region switcher itself belongs to [navigation-shell.md](navigation-shell.md).
