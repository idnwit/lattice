# Lattice principles

Status: draft
Owns: project-wide product and system principles guiding specs, design, and architecture.

Abstract: Five principles govern trade-offs across Lattice. When a proposal conflicts with a principle, the principle wins unless the owner revises it explicitly. Detailed contracts live in the linked documents, not here.

| # | Principle | Core rule |
|---|---|---|
| 1 | End-to-end encrypted, zero trusted servers | Encrypt all peer traffic end to end; relays see ciphertext only. |
| 2 | Low latency first | Connect relay-first, upgrade to direct QUIC, and respond locally without waiting. |
| 3 | Stable core, features as apps | Keep the platform minimal and generic; add features as isolated apps. |
| 4 | Never kill user work | Separate process lifetime from UI, network, and upgradable daemon restarts. |
| 5 | Built for engineers | Favor keyboard-first speed, dense output, and always-visible state over decoration. |

## 1. End-to-end encrypted, zero trusted servers

Trust only pinned identity keys owned by the user. Relays and other infrastructure never hold plaintext, credentials, or content authority.

- Authenticate peers solely by pinned keypairs before exchanging traffic.
- Require no open ports, copied SSH keys, or manual port forwarding.
- Owning specs: [01-connectivity.md](specs/core/01-connectivity.md), [02-reliable.md](specs/core/02-reliable.md), [06-system-model.md](specs/core/06-system-model.md).

## 2. Low latency first

Connect immediately over a relay, then upgrade to a direct QUIC path in the background. A remote terminal stays usable only when connections start fast and interaction never stalls.

- Handle device-local actions immediately without waiting for the worker.
- Render confirmed worker state for shared data rather than guessing mutations.
- Owning specs: [01-connectivity.md](specs/core/01-connectivity.md), [02-reliable.md](specs/core/02-reliable.md), [05-ui-model.md](specs/core/05-ui-model.md).

## 3. Stable core, features as apps

Keep the platform small, generic, and bounded behind narrow contracts. Deliver product features, including coding agents, as isolated WASM apps so features evolve fast without destabilizing the core.

- Isolate each app; share no memory, state, or processes across different apps, and confine app state to the app's bound `worker`, `project`, or `pane` scope.
- Guard every host capability behind explicit manifest-declared permissions.
- Ship trusted built-in apps in v1; third-party store distribution and sandboxing remain `TBD` in [06-system-model.md](specs/core/06-system-model.md).
- Owning docs: [06-system-model.md](specs/core/06-system-model.md), [app_sdk/README.md](specs/app_sdk/README.md), [architecture.md](../.rules/architecture.md).

## 4. Never kill user work

Own process lifetime inside `latticed-proc`, isolated from the network and from `latticed` restarts. Engineers leave shells, servers, and agents running across drops and upgrades.

- Keep worker processes running when a deck disconnects or `latticed` restarts.
- Keep the last confirmed view visible while offline or stalled, then resume from journal or snapshot.
- Process survival across a worker reboot is not guaranteed.
- Owning specs: [04-sync-protocol.md](specs/core/04-sync-protocol.md), [05-ui-model.md](specs/core/05-ui-model.md), [06-system-model.md](specs/core/06-system-model.md).

## 5. Built for engineers

Give pixels to output and keep chrome thin, predictable, and fast to drive from the keyboard. Engineers need immediate visibility into workers, links, and agents without digging through menus.

- Provide a canonical keyboard chord and a visible UI path for every chrome action.
- Share one semantic layout across keyboard-first desktop and thumb-first mobile decks.
- Show every state with shape and hue, never hue alone.
- Owning docs: [design-system/README.md](design-system/README.md), [05-ui-model.md](specs/core/05-ui-model.md), [02-input.md](specs/ui/02-input.md).

## Trade-off rule

When domain-level principles exist in a spec, the design system, or `.rules/`, they specialize this document and must not contradict it.
