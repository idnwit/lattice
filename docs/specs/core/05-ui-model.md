# 05 — UI model

Status: draft
Owns: product UI philosophy, shell layout abstraction, navigation regions, desktop and mobile layout mapping, and interaction principles.

Abstract: Lattice UI is a terminal-first remote workspace with a stable shell. Workers are the primary navigation boundary, and apps replace only pane content. Desktop is keyboard-first and mobile thumb-first, sharing one semantic layout.

```text
┌────────────────────────────────────────────────────────────┐
│ Lattice        ⌘K palette              sync · up to date   │
├──────┬─────────────┬──────────────────────────┬────────────┤
│ rail │ worker      │ workspace                │ tools      │
│ W1   │ sessions    │ tab1 · tab2 · +          │ Files Git  │
│ W2 ⚙ │ gpu-02      │ shell │ editor           │ Ports Agents│
├──────┴─────────────┴──────────────────────────┴────────────┤
│ status: 1.2 · build-01 · direct · 3ms · 2 approvals        │
└────────────────────────────────────────────────────────────┘
```

1. Workers are the primary navigation boundary.
2. Workspaces or projects group sessions (final relationship unresolved).
3. Sessions contain tabs, and tabs contain pane layouts.
4. A pane hosts one app viewer; the platform owns only shell chrome.
5. The deck renders confirmed worker state and never predicts shared state.
6. Desktop is keyboard-first and mobile thumb-first and equally capable, sharing one semantic layout rather than one pixel layout.
7. Empty, loading, offline, failed, and degraded states are first-class UI states.
8. Navigation preserves context, and switching workers never discards per-worker state.

## Layout regions

| Region | Owns | Examples |
|---|---|---|
| Title bar | Global identity and commands | Command palette, sync state |
| Worker rail | Worker selection and status | Worker monogram, link state |
| Worker panel | Worker-scoped objects | Sessions, agents, worker actions |
| Workspace | Active tab and panes | Terminal, editor, browser |
| Tools panel | Contextual tools, following session or pane context | Files, Git, Ports, Agents |
| Status bar | Focus and connection context | Pane id, path, RTT, approvals |

On desktop all regions render at once, as in the opening diagram. The rail selects the visible worker, the workspace shows only that worker's tabs, and the status bar explains focus, connectivity, and pending attention.

```mermaid
flowchart TB
    worker --> wp["workspace or project — TBD: workspace or project?"]
    wp --> session --> tab --> layout --> pane --> viewer["app instance viewer"]
```

## Mobile layout

Mobile shows one region at a time, and region switching replaces content instead of resizing columns. Worker, session, tab, and pane semantics are unchanged.

```text
┌──────────────────────┐   ☰ bottom sheet
│ ☰ build-01 · api ●   │   ┌──────────────────┐
├──────────────────────┤   │ Show             │
│ active region        │   │ • Sessions       │
│ sessions|ws|tools    │   │ • Workspace      │
├──────────────────────┤   │ • Tools          │
│ extra keys / input   │   └──────────────────┘
└──────────────────────┘
```

- Every interactive row is at least 44 px high.
- Splits become swipeable pane pages.
- Thumb-first controls replace hover-dependent actions.

## Interaction principles

1. User intent becomes an action rather than a direct mutation, and views render the confirmed state that returns through sync.
2. Device-local interaction may respond immediately when it changes no shared state.
3. Shared-state edits are refused while no usable worker link exists.
4. The last confirmed tree remains visible during stalled or offline states.
5. Focus, scroll position, window size, and active worker are device-local.
6. Worker switching changes visibility, not ownership or lifecycle.
7. Every destructive action requires explicit confirmation.
8. Every keyboard action needs a visible path, and every touch action a discoverable control.
9. Hover may reveal shortcuts, but must never be the only way to act.

## State presentation

Every state uses shape, hue, and text; hue alone never carries state.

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

## Ownership boundaries

| Layer | Owns |
|---|---|
| This spec | Product UI philosophy and layout abstraction |
| `app_sdk/` | Capability contracts exposed to app code |
| `apps/` | Behavior of built-in apps |
| `ui/` | Concrete screens, flows, copy, gestures, and chords |
| `design-system/` | Tokens, visual primitives, components, and patterns |

## Open questions

- TBD: does `project` replace `workspace`, or are they separate entities?
- TBD: does an all-workers rail entry exist?
- TBD: which objects appear in the title bar on mobile?
- TBD: how are desktop panel widths persisted per device?
- TBD: how are pane pages ordered and labeled on mobile?
