# Product UI specs

Status: draft
Owns: concrete screens, flows, interactions, visual states, chords, gestures, and UI copy.

Abstract: product UI specs describe what the user sees and does. They compose the core UI model, built-in apps, and native capabilities.

```text
core/05-ui-model.md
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
| [00-navigation-shell.md](00-navigation-shell.md) | Shell chrome, worker rail, panels, regions, and status surfaces |
| [01-pairing-connectivity.md](01-pairing-connectivity.md) | Pairing, link-state presentation, recovery, and offline input |
| [02-workspace.md](02-workspace.md) | Sessions, tabs, panes, splits, reattach, and workspace behavior |
| [03-agent-experience.md](03-agent-experience.md) | Agent lifecycle, views, approvals, overview, and media input |
| [04-files-ports-ide.md](04-files-ports-ide.md) | File tree, viewers, browser panes, ports, and IDE access |
| [05-settings.md](05-settings.md) | Settings editor, scopes, worker configuration, and CLI copy |
| [06-logs.md](06-logs.md) | Log viewer behavior |
| [07-keyboard.md](07-keyboard.md) | Canonical chords and platform mapping |

## Boundary

| Layer | Owns |
|---|---|
| [../core/05-ui-model.md](../core/05-ui-model.md) | Layout philosophy and product navigation abstraction |
| [../app_sdk/](../app_sdk/) | Capability contracts exposed to app code |
| [../apps/](../apps/) | Built-in app behavior |
| This folder | Screens, interaction flows, state copy, gestures, and chords |
| [../../design-system/](../../design-system/) | Tokens, visual primitives, components, and reusable patterns |
| [../../architecture/](../../architecture/) | Implementation mechanics |

## Rules

1. UI specs do not redefine protocol, ownership, or synchronization semantics.
2. UI specs do not redefine native capability contracts.
3. UI specs name concrete actions, states, and copy.
4. Mobile behavior lives beside the corresponding desktop flow.
5. Chord tables live only in [07-keyboard.md](07-keyboard.md).
6. Visual primitives link to `docs/design-system/` instead of copying tokens.
7. Unresolved interaction choices use `TBD: <question>`.

## Open questions

- TBD: which UI specs need ASCII wireframes beyond the core layout model?
- TBD: how much exact copy belongs here versus the design-system content guidelines?
