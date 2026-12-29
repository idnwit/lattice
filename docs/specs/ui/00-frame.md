# 00 — Frame

Status: draft
Owns: the deck shell frame — regions, their constraints, and the operating principles of the chrome around app-hosted content.

Abstract: the deck shell is stable chrome around app-hosted panes, and the platform owns the frame. This file specifies the frame generically — what each region is and what constraints govern it — never which app lives inside. Chords live in `02-input.md`; connection-state presentation lives in `03-feedback.md`.

## Operating principles

| Principle | Contract |
|---|---|
| Stable shell | Apps alter chrome only through defined extension surfaces; the frame never changes per app |
| Worker boundary | Switching workers preserves per-worker context |
| One instance | One deck process per data directory, with one main window and the detached windows of [14-windows.md](14-windows.md) |
| Device-local chrome | Focus, scroll, size, and active worker stay local |
| Mobile mapping | Regions become one-at-a-time views and sheets |

The shell layout abstraction — regions, containment hierarchy, and interaction principles — is owned by [../core/05-ui-model.md](../core/05-ui-model.md). This file binds that abstraction to concrete chrome behavior.

## Desktop anatomy

```text
┌────────────────────────────────────────────────────────────┐
│ title bar — global identity, commands, sync                │
├──────┬─────────────┬──────────────────────────┬────────────┤
│ rail │ worker      │ workspace                │ tools      │
│      │ panel       │ tabs and panes           │ panel      │
├──────┴─────────────┴──────────────────────────┴────────────┤
│ status bar — focus, link, context                          │
└────────────────────────────────────────────────────────────┘
```

On desktop all regions render at once in the main window.

| Region | What it is | Constraints |
|---|---|---|
| Title bar | Global strip: identity, global command entry, tools-panel toggle, global actions | Never worker-scoped content |
| Worker rail | Vertical selector of paired workers plus `∗` (all workers), `+` add-worker entry, and `⚙` deck settings entry | One active worker at a time; in 1-column collapsed mode (`52px`, `⌘B`) separates Workers, numeric CPU/RAM/disk status tiles, and Projects/Sessions with dividers, collapsible active-only section toggles, and full-detail tooltips |
| Worker panel | Worker-scoped objects: compact worker card (CPU/RAM/disk widget of [../apps/06-worker-stats.md](../apps/06-worker-stats.md) + status) at top, project/session tree of [07-projects.md](07-projects.md), `@ext/workerpanel` fragments, and bottom `Worker settings` entry | Replaced wholesale on worker switch; hidden when collapsed to the 1-column `52px` rail |
| Workspace | Tabs and split panes of the active worker | Hosts app content only; the frame owns tabs and splits |
| Tools panel | Contextual compact fragments following focus context | Hidden when empty or manually hidden; content is app-contributed |
| Status bar | Persistent bottom strip with platform context, the sync indicator of [03-feedback.md](03-feedback.md), and compact fragments | Always visible |

Examples of tool contributions: file status, version-control summaries, port rows, and agent attention. The list is illustrative, never normative; apps contribute tool fragments through the platform.

## Rules

- FR-1: The frame structure renders identically regardless of which apps are installed.
- FR-2: Apps alter chrome only through defined extension surfaces and never change the frame itself.
- FR-3: The active worker carries the selected treatment; no other worker does.
- FR-4: Pressing the active worker changes nothing.
- FR-5: Switching workers hides one session tree and shows another; nothing is discarded.
- FR-6: Workers keep separate session trees; worker switching changes visibility, never ownership or lifecycle.
- FR-7: A worker entry shows a monogram and its connection state.
- FR-25: A worker entry offers that worker's installed worker-mode apps that have a main surface.
- FR-26: Choosing one of those apps sends its attach intent per [../app_sdk/00-instance-modes.md](../app_sdk/00-instance-modes.md).
- FR-27: The attached main surface opens as a workspace placement of that worker once confirmed.
- FR-28: The rail lists these apps generically and never names or special-cases one app.
- FR-29: Choosing an app that already has a placement on that worker focuses that placement instead of adding one, because worker-mode apps are singletons.
- FR-30: The rail `+` entry opens the add-worker dialog of [09-add-worker.md](09-add-worker.md).
- TBD: which gesture and chord open the worker-app list from a worker entry, and what is its copy?

## Startup selection

- FR-31: Deck startup binds every worker pinned in `config.toml` per PAIR-13 and PAIR-19 of [../core/07-pairing-config.md](../core/07-pairing-config.md), each following the binding state of [06-reconnect.md](06-reconnect.md).
- FR-32: A valid deck config with zero pinned workers starts with an empty worker rail and the first-run empty state of [09-add-worker.md](09-add-worker.md).
- FR-33: The initial active worker is the first pinned worker in `config.toml` order.
- FR-34: `--worker <peer-id>` takes a bare canonical connectivity peer id and selects the initially active pinned worker.
- FR-35: `--worker` naming an unpinned peer fails deck startup.
- FR-36: `--worker` selects only the initial active worker; every pinned worker remains bound.

## Tools-panel visibility

- FR-37: The title-bar tools-panel toggle shows or hides the tools panel and pairs with its chord of [02-input.md](02-input.md).
- FR-38: A manually hidden tools panel stays hidden when new fragments appear.
- FR-39: The toggle never force-shows a tools panel with no visible fragments, because of FR-18.
- FR-41: The toggle and its chord are inert while the tools panel has no visible fragments, and the toggle renders disabled per IN-25 of [02-input.md](02-input.md).
- FR-40: Tools-panel visibility is device-local chrome per FR-8.
- FR-42: The tools panel is visible exactly when at least one fragment is visible per [05-focus-composition.md](05-focus-composition.md) and no manual hide of FR-38 is active.

## Device-local chrome

- FR-8: Focus, scroll position, window size, and active worker are device-local and never synced.
- FR-9: Device-local interaction may respond immediately when it changes no shared state.

## Single instance

- FR-10: Only one deck GUI runs per data directory.
- FR-11: A second instance focuses the main window of the first one and exits.
- FR-12: Only the main window shows the shell frame, and a detached window never repeats it.

## Mobile mapping

Mobile renders one region at a time; region switching replaces content instead of resizing columns. The semantic frame is unchanged.

- FR-13: Every interactive row is at least 44 px high.
- FR-14: Panels become full views with a back control; secondary surfaces become sheets.
- FR-15: A sheet closes on backdrop tap; choosing a region replaces the current view.
- FR-16: Splits become swipeable pane pages.
- FR-17: Thumb-first controls replace hover-dependent actions; hover never gates an action on any platform.

## Empty state principle

- FR-18: The frame never shows a dead region; a region with nothing to show is hidden, collapsed, or replaced by an empty state with a next action.
- FR-19: Region state presentation follows the core UI model without app-specific frame branches.

## Status bar

- FR-20: The status bar is always visible.
- FR-21: Status-bar content is platform context plus compact fragments admitted by the extension contract.

Connection-state meanings and offline presentation live in `03-feedback.md`.

## Open questions

- TBD: do worker-selection chords follow the same rules as a press?
- TBD: what is the mobile entry point for settings?
