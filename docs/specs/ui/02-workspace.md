# 02 — Workspace

Status: draft
Owns: user-facing behavior of sessions, tabs, panes, splits, reattach, and the mobile workspace.

Abstract: the workspace is the worker-owned navigation tree rendered on the deck, defined in [../core/05-ui-model.md](../core/05-ui-model.md); the deck never mutates shared state, every intent becomes a worker action and renders only after confirmation. This spec covers what the user sees and does: creating, splitting, closing, and moving panes, reattach after reconnect, and mobile adaptations. Sync mechanics live in [../core/04-sync-protocol.md](../core/04-sync-protocol.md); chords live in [07-keyboard.md](07-keyboard.md).

Orientation only — hierarchy, regions, and interaction principles are owned by [../core/05-ui-model.md](../core/05-ui-model.md).

| Object | Holds |
|---|---|
| session | tabs, port forwards, agents |
| tab | split tree of panes |
| pane | one app instance viewer |

| Principle | Contract |
|---|---|
| Instance binding | Pane lifecycle follows its instance |
| Recovery | Missing running instances become visible once |
| Mobile | Splits become swipeable pane pages |

## Creating content

- WS-1: `+ Session` creates a session on the active worker.
- WS-2: `+` in the tab bar opens the new-tab menu, listing installed apps plus `Terminal`, `Browser`, `Agent`, and `Open file…`.
- WS-3: `+` in a pane switcher opens an app picker.
- WS-4: Choosing an app sends `create` and opens a pane or tab.
- WS-5: An empty pane shows the idle ring, `empty`, and `Open in this pane`.
- WS-6: Closing an empty pane needs no confirmation.
- WS-7: A shell created in a workspace session starts in that session's folder (proposed).

## Pane actions

- WS-8: A pane id is `<tab>.<pane>` (`1.2`) and appears in its header.
- WS-9: A pane belongs to one worker; layouts never span workers.
- WS-10: Split right and split down create empty panes with app pickers.
- WS-11: Focus moves between panes.
- WS-12: Closing a pane asks for confirmation with an inline card offering `Close` and `Cancel`.
- WS-13: A tab close asks once for all its panes.
- WS-14: After confirmation, the pane shows `closing` until deletion finishes.
- WS-15: A tab context menu offers `Force kill` last, after a separator.
- WS-16: Force kill kills the tab's instances without confirmation.
- WS-17: `Kill session` is destructive and needs confirmation.
- WS-18: Closing the deck never kills PTYs, which live on the worker.

## Pane and instance states

| State | Presentation |
|---|---|
| running | Normal pane with live viewer |
| empty | Idle ring, `empty`, app picker |
| closing | `closing` until processes exit and instance deletes |
| failed | Error glyph, `instance.failed`, `<App> failed` |
| exited shell | Pane closes at once, with no confirmation |
| stalled worker | Last tree stays visible and marked |
| offline worker | Last tree stays visible; edits are refused |

- WS-19: A failed instance keeps its pane.
- WS-20: The failed instance's tab also shows the error glyph.
- WS-21: Only the user closes a failed pane.

## Reattach

Reattach runs when a worker link comes up, including reconnects.

- WS-22: The deck reads `worker/apps` on link-up.
- WS-23: Each listed instance that no pane shows opens in a new tab.
- WS-24: Reattached tabs open in `iid` order and use the app name.
- WS-25: Instances already shown, closing, or missing a compatible package are skipped.
- WS-26: A failed instance reattaches marked failed.
- WS-27: On an empty workspace, the first reattached tab becomes active.
- WS-28: The active tab stays active when possible.

## Offline edits

- WS-29: With no link, the deck refuses edits, shows a message, and queues nothing.

## Session rows

A session row shows:

| Element | Content |
|---|---|
| State glyph | Its busiest pane |
| Name | Session name |
| Port count | Enabled ports as `⇄ n` |
| Tab count | Number of tabs |
| Agents | Nested below with their own state and activity |

Session subtitles can include process names and agent state.
Example: `zsh · cargo · vite` or `claude-code needs approval`.

## Mobile workspace

- WS-30: Splits become swipeable pages, and the switcher shows `pane 1/3`.
- WS-31: `+` in the pane switcher opens an `Add pane` sheet.
- WS-32: A long-press on a tab opens tab actions in a sheet.
- WS-33: `Force kill` is last in the sheet and uses danger styling.
- WS-34: Sessions are grouped by worker in the drawer.
- WS-35: Files can open as tabs or as panes in the current tab.

The region switcher itself belongs to [00-navigation-shell.md](00-navigation-shell.md).

## Open questions

- TBD: does the workspace or project own the folder, and what are the field name and path rules? (see [../core/05-ui-model.md](../core/05-ui-model.md) open questions)
- TBD: should a recently exited shell leave a short session-row notice?
- TBD: should a missing-package instance open with the deck's viewer for the same app id?
- TBD: what are the exact offline-edit message and its placement?
- TBD: what is the exact stalled-tree marker, and does a stalled worker accept or refuse tree actions?
- TBD: what is the maximum number of panes per tab?
- TBD: what are the scrollback size and the restart persistence?
- TBD: what are the memory threshold and the freeze order for least-recently-used tabs?
- TBD: what are the shared cursor and resize policy when two decks view one instance?
