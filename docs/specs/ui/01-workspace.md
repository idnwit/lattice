# 01 — Workspace

Status: draft
Owns: user-facing manipulation of the workspace — creation, split, close, move, resize, focus, reattach, and mobile adaptation — generic across all app types.

Abstract: the workspace is the user-visible surface of the layout hierarchy owned by [../core/05-ui-model.md](../core/05-ui-model.md); this spec defines only how the user manipulates it, never its structure, and rules marked later-slice are product vision waiting on worker methods outside the current contract of [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md). The workspace interaction invariant: the deck never mutates shared state, every user intent becomes a worker action, and the workspace renders only confirmed state — no rule here depends on what runs inside a pane. Sync mechanics live in [../core/04-sync-protocol.md](../core/04-sync-protocol.md); chords live in `02-input.md`.

## The interaction invariant

- WS-1: The deck never applies a workspace edit locally; it sends an intent and renders the confirmed result.
- WS-2: Every manipulation in this spec follows WS-1, with no exceptions.
- WS-3: With no usable worker link, edits are refused with a message and nothing is queued.
- WS-4: The last confirmed layout stays visible while a link is stalled or offline.

## Creation

The user creates three kinds of objects: sessions, tabs, and panes. What a pane then hosts is chosen from the installed apps, independent of the workspace mechanics. Instance-mode terms follow [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).

The project and session tree that sessions are created from lives in `07-projects.md`; the R6 picker content lives in `08-app-picker.md`.

- WS-5: `+ Session` in the tree of `07-projects.md` creates a session inside its project.
- WS-6: `+` in the tab bar sits immediately after the last tab (never pinned to the far-right edge) and opens the app picker of [08-app-picker.md](08-app-picker.md) targeting a new tab in the selected session.
- WS-7: `+` in a pane switcher opens an app picker.
- WS-8: Choosing an entry sends the create or attach intent of its instance mode, and the tab or pane appears only when confirmed.
- WS-9: A pane with no content shows the empty state and an `Open in this pane` action that opens the app picker for that tab.
- WS-10: Closing an empty pane needs no confirmation.
- WS-50: The workspace renders the selected session of [07-projects.md](07-projects.md) and only its active tab, except content shown in a window of [14-windows.md](14-windows.md).
- WS-51: Activating a tab row selects that tab as device-local chrome.
- WS-52: A selected session with no active tab shows a workspace empty state without a tab bar.
- WS-53: A selected session with no active tab shows an `Open app` action that opens the app picker for a new tab in that session.
- WS-54: A confirmed picker creation activates its created tab per AP-33 of [08-app-picker.md](08-app-picker.md).

## Manipulating panes

The manipulation set is split, close, move, and resize; each follows the interaction invariant. Split, move, and resize are later-slice manipulations beyond the current workspace RPC contract of [../app_sdk/14-workspace.md](../app_sdk/14-workspace.md).

- WS-11: Split right and split down create empty panes with app pickers (later slice).
- WS-12: A pane id is `<tab>.<pane>` and appears in its header.
- WS-13: A pane belongs to one worker; layouts never span workers.
- WS-14: Moving a pane reorders or re-nests it within its tab only after confirmation (later slice).
- WS-15: Resizing a pane updates the rendered divider only after confirmation (later slice).
- WS-16: Closing the last pane placement of a pane-mode instance asks confirmation with inline `Close` and `Cancel` because that close intent also ends the instance.
- WS-17: Closing a tab asks once for all its panes.
- WS-18: After close confirmation, the pane shows `closing` until deletion is confirmed.
- WS-19: Destructive kill actions, including `⌘⇧W` force-kill tab, need explicit confirmation and are owned by `03-feedback`-adjacent session menus; the workspace owns only their layout result.
- WS-59: `Force kill` is offered by `⌘⇧W` and as the last item of the tab context menu, and both open the same confirmation.
- WS-60: Force kill uses the destructive confirmation dialog of [07-projects-actions.md](07-projects-actions.md) targeting `workspace.tab.kill`.
- WS-20: Closing the deck never destroys pane content, which lives on the worker.
- WS-21: Closing a project-mode or worker-mode attachment removes only its placement; the instance keeps running.

## Reattach after reconnect

Reattach runs when a worker link comes up, including reconnects. The user sees the confirmed state render in place — nothing they had open is lost visually.

- WS-22: Panes already shown before the disconnect re-render their confirmed state; none close or reset.
- WS-23: Reattach restores exactly confirmed placement records and never infers placements from live instances.
- WS-24: Restored placements appear in confirmed workspace order and use the app name.
- WS-25: A placement whose instance is closing, missing, or incompatible shows platform state rather than creating a replacement instance.
- WS-26: The previously active tab stays active when it still exists.
- WS-47: When an instance leaves `/instances` of [../app_sdk/11-instance-directory.md](../app_sdk/11-instance-directory.md), the deck drops its viewer attachment and instance-state subscription.
- WS-48: A placement of an instance absent from `/instances` shows the absent-instance placeholder.
- WS-49: The absent-instance placeholder is a non-app placeholder, distinct from the absent-state placeholder of WH-19 of [../app_sdk/15-wasm-runtime-host.md](../app_sdk/15-wasm-runtime-host.md).

## Tab context menu

- WS-55: A tab row exposes a context menu with `Rename`, `Open in new window`, `Close`, and destructive `Force kill` last after a separator.
- WS-56: Tab `Rename` opens the device-local rename prompt of [07-projects-actions.md](07-projects-actions.md) targeting `workspace.tab.rename`.
- WS-57: Tab `Close` opens the destructive confirmation dialog of [07-projects-actions.md](07-projects-actions.md) targeting `workspace.tab.close`.
- WS-58: Prompt and confirmation submission, cancellation, inline error retention, and close behavior follow [07-projects-actions.md](07-projects-actions.md).

## Focus model

- WS-27: At most one pane per window holds focus, and the focused pane of the active window receives input.
- WS-28: Focus moves between panes of the active tab and never crosses tabs implicitly.
- WS-29: The focused pane carries a visible focus treatment distinct from selection.
- WS-30: Focus, scroll position, and active tab are device-local, kept per window, and survive reattach.
- WS-31: Focus switches to the newly created pane only when the user created it deliberately.

## Disconnected and stale content

`03-feedback` owns state semantics and copy; this spec owns only the pane-level presentation.

- WS-32: A pane whose link is stalled keeps its last confirmed content visible, dimmed, with a stalled border treatment.
- WS-33: A pane whose worker is offline keeps its last confirmed content visible and refuses input.
- WS-34: Content state uses shape plus hue plus text, never hue alone.
- WS-35: A failed pane keeps its content visible until the user closes it.
- WS-42: A failed pane's content is its last accepted tree, marked with the error square and a failed label.
- WS-43: A failed pane whose last tree was incompatible keeps only the placeholder of [../app_sdk/01-view-tree-encoding.md](../app_sdk/01-view-tree-encoding.md) VE-18.
- WS-44: A stalled link keeps pane input flowing, and `03-feedback` reports that input as in flight.
- WS-45: A pane whose link is connecting or asleep takes the offline treatment of WS-33.
- WS-46: A stale pane header shows the link glyph and label of `03-feedback`.

## Mobile workspace

Mobile shows one pane at a time; the manipulation set is unchanged and remapped to gestures. Pagination of split panes follows split timing and is therefore later-slice, not PoC.

- WS-36: Splits become swipeable pages, and the switcher shows position as `pane n/m` (later slice).
- WS-37: `+` in the pane switcher opens an `Add pane` sheet.
- WS-38: A long-press on a tab opens tab actions in a sheet.
- WS-39: Destructive entries sit last in sheets with danger styling.
- WS-40: Drag manipulation of dividers is absent; resize is a fixed set of page arrangements (TBD: which arrangements?).
- WS-41: Sessions are grouped by worker in the drawer.

## Illustrative example

Example only, not normative: a terminal app filling a pane — the workspace treats it identically to any other app; only the viewer inside differs.

## Open questions

- TBD: what is the exact resize gesture set on desktop and mobile?
- TBD: what is the maximum number of panes per tab?
- TBD: what is the failed-pane label copy? Interim: `<app> failed`.
- TBD: what is the unavailable-viewer placeholder copy of PP-48 of [../app_sdk/12-package-viewer.md](../app_sdk/12-package-viewer.md)? Interim: `Viewer unavailable`.
- TBD: are the interim stale treatments in `docs/design-system/components.md` › Pane header final, or do they need new tokens?
- TBD: does moving a pane across tabs within one session exist, or only within a tab?
- TBD: what happens to focus when the focused pane closes?
- TBD: what are the mobile page arrangements for WS-40?
- TBD: what is the WS-52 empty-session workspace copy? Interim: `No tabs` and `Add an app to start this session`.
- TBD: what is the WS-9 empty-tab copy? Interim: `No app open` and `Open an app in this pane`.
- TBD: what is the WS-53 empty-session action copy? Interim: `Open app`.
