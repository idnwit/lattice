# 00 — Navigation shell

Status: draft
Owns: app chrome, worker rail, panels, tab area, status surfaces, chrome-level sync indicator, and platform navigation.

Abstract: this file is the source of truth for deck chrome on desktop and mobile. Canonical chords live in [07-keyboard.md](07-keyboard.md).

The deck shell is stable chrome around app-hosted panes.

```text
title bar  ─ global identity, command palette, sync
rail       ─ workers and link state
panel      ─ worker-scoped sessions, agents, actions
workspace  ─ active tabs and panes
tools      ─ contextual files, git, ports, agents
status     ─ focus, link, latency, approvals
```

| Principle | Contract |
|---|---|
| Stable shell | Apps replace pane content only |
| Worker boundary | Switching workers preserves per-worker context |
| One instance | One deck process per data directory |
| Device-local chrome | Focus, scroll, size, and active worker stay local |
| Mobile mapping | Regions become one-at-a-time views and sheets |

## Desktop anatomy

The desktop shell has five regions.

| Region | Content |
|---|---|
| Title bar | App identity, command-palette entry, sync state, global actions |
| Worker rail | Paired workers, active worker, Settings entry |
| Worker panel | Worker card, `+ Session`, `+ Agent`, sessions list |
| Workspace | Tabs and split panes for the active worker |
| Tools panel | Files, Git, Ports, Agents tabs |

The status bar stays visible. It shows focused pane context, worker link, RTT, and pending approvals.

## Worker rail

- Each paired worker shows a monogram and connection state.
- The active worker has the selected treatment. No other worker does.
- A press selects that worker and links to it when needed.
- A press on the active worker changes nothing.
- Workers keep separate session trees. Switching hides one tree and shows another.
- Numbered worker-selection chords select a rail entry. TBD: do they follow the same rules as a press?
- The Settings button sits at the rail bottom. Its active state uses the same selected look.

TBD: does the `∗` all-workers rail entry exist? No behavior is specified.

## Global status surfaces

- The rail and status bar expose the active worker's link state.
- The status bar shows path type and RTT. A stalled link shows no RTT.
- The sync indicator shows `sync · up to date`, `sync · syncing`, or `sync · offline`.
- Pending approvals surface through the status bar and Agents badge.

Link-state meanings and offline input notices live in [01-pairing-connectivity.md](01-pairing-connectivity.md). The sync indicator copy above is owned here.

## Empty states

- With no paired worker, the workspace shows `No worker yet.` and `Add worker`.
- `Add worker` opens the pairing dialog from [01-pairing-connectivity.md](01-pairing-connectivity.md).

TBD: should the title bar also expose `Add worker`, as older canvas art suggests?

## Command palette

- The command-palette chord opens the command palette.
- Results can group pane, worker, and agent actions.
- The selected row uses the standard selected treatment.

TBD: what are the command sources, ranking, sections, footer hints, and empty-state copy?

## Single instance

- Only one deck GUI runs per data dir.
- A second instance focuses the first one and exits.
- The user sees no new window or duplicate shell.

## Mobile shell

Mobile uses the same model in a thumb-first layout. Every interactive row is at least 44px.

- The app bar shows region switching, session, worker, link, and enabled ports.
- `☰` opens a bottom sheet headed `Show`.
- The sheet offers `Sessions`, `Workspace`, and `Tools` rows.
- A backdrop tap closes the sheet.
- The chosen region replaces the workspace and hides the sheet.
- A panel region has a back control, its name, and `☰`.
- The workspace tools button opens the right panel directly.
- Live ports open in the in-app browser. Long-press copies the URL.

TBD: what is the exact mobile entry point for Settings?
