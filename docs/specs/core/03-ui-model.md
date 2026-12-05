# 03 — UI model

Status: draft
Owns: product UI philosophy, shell layout abstraction, navigation regions, desktop and mobile layout mapping, and interaction principles.

## Design

Lattice UI is a terminal-first remote workspace. The shell is stable; apps replace only the content inside panes.

```text
┌──────────────────────────────────────────────────────────────┐
│ title bar: identity · command palette · sync · actions       │
├──────┬──────────────┬──────────────────────────┬────────────┤
│ rail │ worker panel │ workspace tabs + panes   │ tools      │
│      │ sessions     │                          │ files/etc  │
├──────┴──────────────┴──────────────────────────┴────────────┤
│ status: pane context · worker link · rtt · approvals         │
└──────────────────────────────────────────────────────────────┘
```

1. Workers are the primary navigation boundary.
2. Workspaces or projects group sessions. Their final relationship is unresolved.
3. Sessions contain tabs. Tabs contain pane layouts.
4. A pane hosts one app viewer. The platform owns only shell chrome.
5. The deck renders confirmed worker state. It never predicts shared state.
6. Desktop is keyboard-first. Mobile is thumb-first and equally capable.
7. Desktop and mobile share one semantic layout, not one pixel layout.
8. Every state uses shape, hue, and text. Hue alone never carries state.
9. Empty, loading, offline, failed, and degraded states are first-class UI states.
10. Navigation must preserve context. Switching workers never discards per-worker state.

## Details

### Layout regions

| Region | Owns | Examples |
|---|---|---|
| Title bar | Global identity and commands | Command palette, sync state |
| Worker rail | Worker selection and status | Worker monogram, link state |
| Worker panel | Worker-scoped objects | Sessions, agents, worker actions |
| Workspace | Active tab and panes | Terminal, editor, browser |
| Tools panel | Contextual tools | Files, Git, Ports, Agents |
| Status bar | Focus and connection context | Pane id, path, RTT, approvals |

```text
worker
  └─ workspace or project        TBD: final entity relationship
       └─ session
            └─ tab
                 └─ layout
                      └─ pane → app instance viewer
```

### Desktop layout

```text
┌──────────────────────────────────────────────────────────────┐
│ Lattice        ⌘K command palette        sync · up to date  │
├──────┬──────────────┬──────────────────────────┬────────────┤
│  W1  │ build-01     │ tab 1 · tab 2 · +        │ Files      │
│  W2  │ + Session    │ ┌─────────┬────────────┐ │ Git        │
│      │ api-server   │ │ shell   │ editor     │ │ Ports      │
│      │ web          │ │         │            │ │ Agents     │
│  ⚙   │ gpu-02       │ └─────────┴────────────┘ │            │
├──────┴──────────────┴──────────────────────────┴────────────┤
│ 1.2 · build-01 · direct · 3ms · 2 approvals                  │
└──────────────────────────────────────────────────────────────┘
```

- The rail selects the visible worker.
- The worker panel shows objects owned by that worker.
- The workspace shows only the active worker's tabs.
- The tools panel follows the selected session or pane context.
- The status bar explains focus, connectivity, and pending attention.

### Mobile layout

Mobile shows one region at a time. Region switching replaces content instead of resizing columns.

```text
┌────────────────────────────┐
│ ☰ build-01 · api-server ● │
├────────────────────────────┤
│                            │
│ active region              │
│ sessions | workspace |     │
│ tools                    │ │
│                            │
├────────────────────────────┤
│ extra keys / primary input │
└────────────────────────────┘
```

```text
☰ bottom sheet
┌────────────────────────────┐
│ Show                       │
│ • Sessions                 │
│ • Workspace                │
│ • Tools                    │
└────────────────────────────┘
```

- Every interactive row is at least 44 px high.
- Splits become swipeable pane pages.
- Thumb-first controls replace hover-dependent actions.
- Mobile keeps the same worker, session, tab, and pane semantics.

### Interaction principles

1. User intent becomes an action. The deck never mutates shared state directly.
2. Confirmed state returns through sync. Views render the confirmed result.
3. Device-local interaction may respond immediately when it changes no shared state.
4. Shared-state edits are refused while no usable worker link exists.
5. The last confirmed tree remains visible during stalled or offline states.
6. Focus, scroll position, window size, and active worker are device-local.
7. Worker switching changes visibility, not ownership or lifecycle.
8. Every destructive action requires explicit confirmation.
9. Every keyboard action needs a visible path. Every touch action needs a discoverable control.
10. Hover may reveal shortcuts, but must never be the only way to act.

### State presentation

| State | Required presentation |
|---|---|
| Loading | Shape plus text or spinner treatment |
| Connected | Shape, hue, and text or label |
| Connecting | Indeterminate shape plus text |
| Stalled | Distinct shape plus `stalled` text |
| Offline | Distinct shape plus `offline` text |
| Failed | Error shape plus stable error code |
| Degraded | Warning shape plus explanation |
| Empty | Helpful empty copy plus next action |

Exact visual treatment belongs to `docs/design-system/`. Exact screen copy belongs to `docs/specs/ui/`.

### Ownership boundaries

| Layer | Owns |
|---|---|
| This spec | Product UI philosophy and layout abstraction |
| `app_sdk/ui/` | Viewer API, input events, host views, and deck-side capabilities |
| `apps/` | Behavior of built-in apps |
| `ui/` | Concrete screens, flows, copy, gestures, and chords |
| `design-system/` | Tokens, visual primitives, components, and patterns |

### Open questions

- TBD: does `project` replace `workspace`, or are they separate entities?
- TBD: does an all-workers rail entry exist?
- TBD: which objects appear in the title bar on mobile?
- TBD: how are desktop panel widths persisted per device?
- TBD: how are pane pages ordered and labeled on mobile?
