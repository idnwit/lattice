# Specs

Status: draft
Owns: the normative contract taxonomy for Lattice.

## Design

Specs define what must hold. Architecture explains implementation. The design system explains visual primitives.

```text
core
  ← app_sdk/core
  ← app_sdk/ui
  ← apps
  ← product ui
```

| Layer | Owns | Must not define |
|---|---|---|
| [core/](core/) | System invariants, connectivity, synchronization, and product UI philosophy | Screen copy, app-specific behavior, implementation mechanics |
| [app_sdk/](app_sdk/) | Native capabilities and UI runtime exposed to apps | Transport, identity, ownership, reducer mechanics |
| [apps/](apps/) | Behavior of built-in apps | New platform capabilities, wire protocols, shell UX |
| [ui/](ui/) | Concrete screens, flows, interactions, copy, gestures, and chords | Protocols, app behavior, visual tokens |

## Details

### Reading order

1. Start with [core/00-system-model.md](core/00-system-model.md).
2. Read [core/01-connectivity.md](core/01-connectivity.md) and [core/02-sync-protocol.md](core/02-sync-protocol.md).
3. Read [core/03-ui-model.md](core/03-ui-model.md) for the product layout abstraction.
4. Read [app_sdk/](app_sdk/) before designing or changing an app.
5. Read [apps/](apps/) for built-in app behavior.
6. Read [ui/](ui/) for concrete user-facing interaction.

### Dependency rules

1. `core` depends on no other spec layer.
2. `app_sdk/core` composes `core` only.
3. `app_sdk/ui` composes `core` and `app_sdk/core`.
4. `apps` compose `core` and `app_sdk`.
5. `ui` composes `core` and `apps`.
6. No layer may redefine a lower layer.
7. A missing primitive belongs in the lowest layer that can own it.

### Document format

Every spec uses exactly two major sections:

1. `## Design` — one sparse A4 abstraction page.
2. `## Details` — visual expansion, rules, diagrams, tables, constants, and edge cases.

The full RFC style rules live in [.rules/docs-style.md](../../.rules/docs-style.md).

### Boundaries

| Area | Owner |
|---|---|
| Implementation mechanics | [../architecture/](../architecture/) |
| Visual tokens and components | [../design-system/](../design-system/) |
| Milestones and delivery status | [../ROADMAP.md](../ROADMAP.md) |
| Product screens and interaction | [ui/](ui/) |
| Install, update, and node-operation contracts | [operations/](operations/) |

### Auxiliary operations

[operations/](operations/) is outside the app SDK dependency chain. It composes `core` for install, update, service, and log-operation behavior. It must not define app capabilities, app behavior, or product screens.
