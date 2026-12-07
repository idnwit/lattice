# 00 — Frame

Status: draft
Owns: the deck shell frame — regions, their constraints, and the operating principles of the chrome around app-hosted content.

Abstract: the deck shell is stable chrome around app-hosted panes, and the platform owns the frame. This file specifies the frame generically — what each region is and what constraints govern it — never which app lives inside. Chords live in `02-input.md`; connection-state presentation lives in `03-feedback.md`.

## Operating principles

| Principle | Contract |
|---|---|
| Stable shell | Apps replace pane content only; the frame never changes per app |
| Worker boundary | Switching workers preserves per-worker context |
| One instance | One deck process per data directory |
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

On desktop all regions render at once.

| Region | What it is | Constraints |
|---|---|---|
| Title bar | Global strip: identity, global command entry, sync state, global actions | Never worker-scoped content |
| Worker rail | Vertical selector of paired workers plus the settings entry | One active worker at a time; settings entry uses the same selected treatment |
| Worker panel | Worker-scoped objects: sessions, agents, worker actions | Replaced wholesale on worker switch |
| Workspace | Tabs and split panes of the active worker | Hosts app content only; the frame owns tabs and splits |
| Tools panel | Contextual tool surfaces following session or pane context | Hidden or collapsed when empty; content is app-contributed |
| Status bar | Persistent bottom strip | Always visible |

Examples of tool surfaces: file trees, version control, port listings, agent queues. The list is illustrative, never normative; apps contribute tool surfaces through the platform.

## Rules

- FR-1: The frame renders identically regardless of which apps are installed.
- FR-2: Apps replace pane content only and never alter chrome.
- FR-3: The active worker carries the selected treatment; no other worker does.
- FR-4: Pressing the active worker changes nothing.
- FR-5: Switching workers hides one session tree and shows another; nothing is discarded.
- FR-6: Workers keep separate session trees; worker switching changes visibility, never ownership or lifecycle.
- FR-7: A worker entry shows a monogram and its connection state.

## Device-local chrome

- FR-8: Focus, scroll position, window size, and active worker are device-local and never synced.
- FR-9: Device-local interaction may respond immediately when it changes no shared state.

## Single instance

- FR-10: Only one deck GUI runs per data directory.
- FR-11: A second instance focuses the first one and exits.
- FR-12: The user never sees a duplicate shell.

## Mobile mapping

Mobile renders one region at a time; region switching replaces content instead of resizing columns. The semantic frame is unchanged.

- FR-13: Every interactive row is at least 44 px high.
- FR-14: Panels become full views with a back control; secondary surfaces become sheets.
- FR-15: A sheet closes on backdrop tap; choosing a region replaces the current view.
- FR-16: Splits become swipeable pane pages.
- FR-17: Thumb-first controls replace hover-dependent actions; hover never gates an action on any platform.

## Empty state principle

- FR-18: The frame never shows a dead region; a region with nothing to show is hidden, collapsed, or replaced by an empty state with a next action.
- FR-19: Empty, loading, offline, and degraded presentations are first-class frame states, not app afterthoughts.

## Status bar

- FR-20: The status bar is always visible.
- FR-21: The status bar shows classes of context only: focused pane identity, worker link state, path and latency, pending attention.
- FR-22: A stalled link shows no latency value.

Connection-state meanings and offline presentation live in `03-feedback.md`.

## Command palette

The command palette is system chrome: one overlay surface opened by its chord, which lives in `02-input.md`.

- FR-23: Results may group navigation entries and actions in sections.
- FR-24: The selected row uses the standard selected treatment; no other row does.
- FR-25: The palette renders identically regardless of which apps are installed; app-contributed entries reach it only through the generic extension mechanisms.

## Open questions

- TBD: which sources feed the command palette, how are results ranked, and which sections exist?

- TBD: does an all-workers rail entry exist?
- TBD: do worker-selection chords follow the same rules as a press?
- TBD: what is the mobile entry point for settings?
- TBD: how are desktop panel widths persisted per device?
- TBD: which objects appear in the title bar on mobile?
