# 01 — Workspace

Status: draft
Owns: user-facing manipulation of the workspace — creation, split, close, move, resize, focus, reattach, and mobile adaptation — generic across all app types.

Abstract: the workspace is the user-visible surface of the layout hierarchy owned by [../core/05-ui-model.md](../core/05-ui-model.md); this spec defines only how the user manipulates it, never its structure. The workspace interaction invariant: the deck never mutates shared state, every user intent becomes a worker action, and the workspace renders only confirmed state — no rule here depends on what runs inside a pane. Sync mechanics live in [../core/04-sync-protocol.md](../core/04-sync-protocol.md); chords live in `02-input.md`.

## The interaction invariant

- WS-1: The deck never applies a workspace edit locally; it sends an intent and renders the confirmed result.
- WS-2: Every manipulation in this spec follows WS-1, with no exceptions.
- WS-3: With no usable worker link, edits are refused with a message and nothing is queued.
- WS-4: The last confirmed layout stays visible while a link is stalled or offline.

## Creation

The user creates three kinds of objects: sessions, tabs, and panes. What a pane then hosts is chosen from the installed apps, independent of the workspace mechanics.

- WS-5: `+ Session` creates a session on the active worker.
- WS-6: `+` in the tab bar opens the new-tab menu of installed apps.
- WS-7: `+` in a pane switcher opens an app picker.
- WS-8: Choosing an entry sends a `create` intent, and the new tab or pane appears only when confirmed.
- WS-9: A pane with no content shows the empty state and an `Open in this pane` action.
- WS-10: Closing an empty pane needs no confirmation.

## Manipulating panes

The manipulation set is split, close, move, and resize; each follows the interaction invariant.

- WS-11: Split right and split down create empty panes with app pickers.
- WS-12: A pane id is `<tab>.<pane>` and appears in its header.
- WS-13: A pane belongs to one worker; layouts never span workers.
- WS-14: Moving a pane reorders or re-nests it within its tab only after confirmation.
- WS-15: Resizing a pane updates the rendered divider only after confirmation.
- WS-16: Closing a pane asks for confirmation with an inline card offering `Close` and `Cancel`.
- WS-17: Closing a tab asks once for all its panes.
- WS-18: After close confirmation, the pane shows `closing` until deletion is confirmed.
- WS-19: Destructive kill actions need confirmation and are owned by `03-feedback`-adjacent session menus; the workspace owns only their layout result.
- WS-20: Closing the deck never destroys pane content, which lives on the worker.

## Reattach after reconnect

Reattach runs when a worker link comes up, including reconnects. The user sees the confirmed state render in place — nothing they had open is lost visually.

- WS-21: Panes already shown before the disconnect re-render their confirmed state; none close or reset.
- WS-22: Each confirmed instance that no pane shows opens in a new tab.
- WS-23: Reattached tabs open in stable order and use the app name.
- WS-24: Instances already shown, closing, or incompatible are skipped.
- WS-25: The previously active tab stays active when it still exists.

## Focus model

- WS-26: Exactly one pane per workspace holds focus and receives input.
- WS-27: Focus moves between panes of the active tab and never crosses tabs implicitly.
- WS-28: The focused pane carries a visible focus treatment distinct from selection.
- WS-29: Focus, scroll position, and active tab are device-local and survive reattach.
- WS-30: Focus switches to the newly created pane only when the user created it deliberately.

## Disconnected and stale content

`03-feedback` owns state semantics and copy; this spec owns only the pane-level presentation.

- WS-31: A pane whose link is stalled keeps its last confirmed content visible, dimmed, with a stalled border treatment.
- WS-32: A pane whose worker is offline keeps its last confirmed content visible and refuses input.
- WS-33: Content state uses shape plus hue plus text, never hue alone.
- WS-34: A failed pane keeps its content visible until the user closes it.

## Mobile workspace

Mobile shows one pane at a time; the manipulation set is unchanged and remapped to gestures.

- WS-35: Splits become swipeable pages, and the switcher shows position as `pane n/m`.
- WS-36: `+` in the pane switcher opens an `Add pane` sheet.
- WS-37: A long-press on a tab opens tab actions in a sheet.
- WS-38: Destructive entries sit last in sheets with danger styling.
- WS-39: Drag manipulation of dividers is absent; resize is a fixed set of page arrangements (TBD: which arrangements?).
- WS-40: Sessions are grouped by worker in the drawer.

## Illustrative example

Example only, not normative: a terminal app filling a pane — the workspace treats it identically to any other app; only the viewer inside differs.

## Open questions

- TBD: what is the exact resize gesture set on desktop and mobile?
- TBD: what is the maximum number of panes per tab?
- TBD: what are the exact dimmed and border treatments for stalled panes — tokens or new entries?
- TBD: does moving a pane across tabs within one session exist, or only within a tab?
- TBD: what happens to focus when the focused pane closes?
- TBD: what are the mobile page arrangements for WS-39?
