# UI

Status: draft
Owns: the generic interaction frame of the deck — how the system's UI operates, plus the mechanisms apps use to extend it.

Abstract: this layer specifies the deck UI generically — chrome regions, workspace manipulation, input resolution, feedback presentation, and app-extensibility mechanisms. It never contains application-specific content: what a terminal, agent, or file viewer does inside a pane lives in the apps layer or is implementation-time detail. No rule here depends on which apps are installed.

1. Core specs own transport, sync, identity, and the ui-model abstraction; this layer binds them to user-facing behavior.
2. App-facing contracts live in [../app_sdk/](../app_sdk/); this layer owns only what the user sees and does.
3. Design tokens live in [../../design-system/tokens.json](../../design-system/tokens.json); these files name tokens, never hard-code values.

## Documents

| Document | Subject |
|---|---|
| [00-frame.md](00-frame.md) | Shell chrome regions, constraints, worker-rail app entry, command palette, single instance, mobile mapping |
| [01-workspace.md](01-workspace.md) | Sessions, tabs, panes: creation, manipulation, focus, reattach, mobile adaptation |
| [02-input.md](02-input.md) | Canonical chrome chords, platform mapping, conflict resolution, focus chain |
| [03-feedback.md](03-feedback.md) | Connection-state presentation, sync indicator, input-loss notices, empty states |
| [04-extensibility.md](04-extensibility.md) | How apps reach the user: panes, chrome fragments, host views, settings, effects, chords |
| [05-focus-composition.md](05-focus-composition.md) | Focus context states and focus-driven composition of extension regions |
| [06-reconnect.md](06-reconnect.md) | Deck worker-binding rebuild on a new connection and its mapping to core connection states |
| [07-projects.md](07-projects.md) | Project and session tree in the worker panel: content, order, creation dialogs, selection |
| [07-projects-actions.md](07-projects-actions.md) | Project, session, and tab context menus, rename prompts, destructive confirmations, and error codes |
| [08-app-picker.md](08-app-picker.md) | R6 app picker content and creation behavior: host-supplied entries, local test sample, always create, create-then-attach |
| [09-add-worker.md](09-add-worker.md) | Add-worker surface: first-run and rail entries, paste dialog, result, live application |
| [10-settings.md](10-settings.md) | Settings tab (`⌘,`), app settings rows and their storage, worker settings page, and `no-content` empty state |
| [11-shortcuts.md](11-shortcuts.md) | User-editable shortcuts: defaults, editing, conflicts, storage, and the macOS Option key |
| [12-terminal-overlays.md](12-terminal-overlays.md) | New-rows button and clipboard notice over a terminal pane |
| [13-input-methods.md](13-input-methods.md) | Input methods and dead keys: committed text, composing text, keys while composing |
| [14-windows.md](14-windows.md) | Detached windows: one session or one tab in its own OS window, and what each window keeps |
| [15-palette.md](15-palette.md) | Command palette: one overlay surface, platform entries in v1, open ranking questions |

## Dependency rules

1. Every document here composes `../core/` and `../app_sdk/` contracts only.
2. No document may restate core or contract rules; it links them.
3. Documents reference each other freely within this layer.
4. Application-specific behavior never enters this layer.
5. Lower layers (`core`, `app_sdk`) never reference this layer.

## Open questions

- TBD: how much of the mobile mapping belongs here versus in per-platform implementation detail?
