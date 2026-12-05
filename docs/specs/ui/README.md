# Product UI specs

Status: draft
Owns: concrete screens, flows, interactions, visual states, chords, gestures, and UI copy.

## Design

Product UI specs describe what the user sees and does. They compose the core UI model, built-in apps, and native capabilities.

```text
core/03-ui-model.md
  ↓ layout philosophy
apps/*.md
  ↓ app behavior
ui/*.md
  ↓ concrete interaction contract
design-system/
  ↓ visual primitives
```

| File | Owns |
|---|---|
| [navigation-shell.md](navigation-shell.md) | Shell chrome, worker rail, panels, regions, and status surfaces |
| [pairing-connectivity.md](pairing-connectivity.md) | Pairing, link states, recovery, offline input, and sync states |
| [workspace.md](workspace.md) | Sessions, tabs, panes, splits, reattach, and workspace behavior |
| [agent-experience.md](agent-experience.md) | Agent lifecycle, views, approvals, overview, and media input |
| [files-ports-ide.md](files-ports-ide.md) | File tree, viewers, browser panes, ports, and IDE access |
| [settings.md](settings.md) | Settings editor, scopes, worker configuration, and CLI copy |
| [logs.md](logs.md) | Log viewer behavior |
| [keyboard.md](keyboard.md) | Canonical chords and platform mapping |

## Details

### Boundary

| Layer | Owns |
|---|---|
| [../core/03-ui-model.md](../core/03-ui-model.md) | Layout philosophy and product navigation abstraction |
| [../app_sdk/ui/](../app_sdk/ui/) | Viewer runtime and deck-side capabilities |
| [../apps/](../apps/) | Built-in app behavior |
| This folder | Screens, interaction flows, state copy, gestures, and chords |
| [../../design-system/](../../design-system/) | Tokens, visual primitives, components, and reusable patterns |
| [../../architecture/](../../architecture/) | Implementation mechanics |

### Rules

1. UI specs do not redefine protocol, ownership, synchronization, or reducer semantics.
2. UI specs do not redefine native capability contracts.
3. UI specs name concrete actions, states, and copy.
4. Mobile behavior lives beside the corresponding desktop flow.
5. Chord tables live only in [keyboard.md](keyboard.md).
6. Visual primitives link to `docs/design-system/` instead of copying tokens.
7. Unresolved interaction choices use `TBD: <question>`.

### Open questions

- TBD: which UI specs need ASCII wireframes beyond the core layout model?
- TBD: how much exact copy belongs here versus the design-system content guidelines?
