# Specs

Status: draft
Owns: the normative contract taxonomy for Lattice.

Specs define what must hold. Architecture explains implementation. The design system explains visual primitives.

Arrows point from a composing layer to the layer it references.

```mermaid
flowchart LR
    apps --> app_sdk --> core
    ui --> app_sdk
    apps --> core
    ui --> core
```

| Layer | Owns | Must not define |
|---|---|---|
| [core/](core/) | System invariants, connectivity, synchronization, and product UI philosophy | Screen copy, app-specific behavior, implementation mechanics |
| [app_sdk/](app_sdk/) | Capability contracts exposed to app code, one flat file per domain | Transport, identity, sync mechanics |
| [apps/](apps/) | Behavior of built-in apps | New platform capabilities, wire protocols, shell UX |
| [ui/](ui/) | Concrete screens, flows, interactions, copy, gestures, and chords | Protocols, app behavior, visual tokens |
| [operations/](operations/) | Binaries, install, logs, and operational behavior of nodes | Transport, sync, app capabilities, product UI |

## Reading order

1. Read the stack bottom-up: [core/01-connectivity.md](core/01-connectivity.md), [core/02-reliable.md](core/02-reliable.md), [core/03-rpc.md](core/03-rpc.md), [core/04-sync-protocol.md](core/04-sync-protocol.md), [core/05-ui-model.md](core/05-ui-model.md).
2. Read [core/06-system-model.md](core/06-system-model.md) for how the pieces work together — or start there for the big picture.
3. Read [app_sdk/](app_sdk/) before designing or changing an app.
4. Read [apps/](apps/) for built-in app behavior.
5. Read [ui/](ui/) for concrete user-facing interaction.

## Dependency rules

1. `core` depends on no other spec layer.
2. `app_sdk` composes `core` only.
3. `apps` compose `core` and `app_sdk`.
4. `ui` composes `core` and `app_sdk`.
5. No layer may redefine a lower layer; references point downward only.
6. A missing primitive belongs in the lowest layer that can own it.

## Document format

Every spec is one flat document: an abstract of at most 5 sentences, then topic sections — diagrams, tables, rules, constants, edge cases — ending with open questions.

The full RFC style rules live in [.rules/docs-style.md](../../.rules/docs-style.md).

## Boundaries

| Area | Owner |
|---|---|
| Implementation mechanics | [../architecture/](../architecture/) |
| Visual tokens and components | [../design-system/](../design-system/) |
| Milestones and delivery status | [../ROADMAP.md](../ROADMAP.md) |
| Product screens and interaction | [ui/](ui/) |
| Install, update, and node-operation contracts | [operations/](operations/) |

## Auxiliary operations

[operations/](operations/) is outside the app SDK dependency chain. It composes `core` for install, update, service, and log-operation behavior. It must not define app capabilities, app behavior, or product screens.
