# 06 — System model

Status: draft
Owns: how node types, pairing, apps, and the spec layers compose into one product.

Abstract: Lattice is a peer-to-peer terminal: workers run processes, decks steer them. No server is trusted; all content is end-to-end encrypted. This file is the map: each mechanism belongs to a lower spec and is linked, not repeated.

```mermaid
flowchart TB
    subgraph infra["untrusted infrastructure"]
        relay["relay: forwards ciphertext only, coordinates paths"]
    end
    deck <-->|QUIC| worker
    relay <-->|"E2E encrypted, relay-first then direct"| deck
    relay <-->|"E2E encrypted, relay-first then direct"| worker
```

| Node | Runs | Authority |
|---|---|---|
| Worker | `latticed` + `latticed-proc` | Files, processes, sessions, shared state |
| Deck | UI, viewers, replicas | Device-local state only |
| Relay | Forwarder | None — sees ciphertext only |

Inside a worker: `latticed` owns connectivity, sync, and apps; `latticed-proc` owns processes and journals, never networks, and survives `latticed` restarts.

- SM-1. No infrastructure node ever holds plaintext or content authority.
- SM-2. A deck is a remote view: it sends actions and renders confirmed worker state.
- SM-3. Coding agents are ordinary app instances; the platform special-cases none.
- SM-4. Everything that syncs is a stream; layouts and UI state cross nodes as data.
- SM-5. Disconnecting any deck or restarting `latticed` never kills a worker process.
- SM-6. Peer identity is a keypair per node, owned by [01-connectivity.md](01-connectivity.md).

## Layer stack

| Layer | Spec | Gives |
|---|---|---|
| Connectivity | [01-connectivity.md](01-connectivity.md) | Peer identity, datagrams, relay-or-direct, hole-punching |
| Reliable | [02-reliable.md](02-reliable.md) | Authenticated QUIC, one connection per peer pair |
| RPC | [03-rpc.md](03-rpc.md) | rpc-call-per-stream, named channels |
| Sync | [04-sync-protocol.md](04-sync-protocol.md) | Streams syncing state and journals |
| UI model | [05-ui-model.md](05-ui-model.md) | Layout abstraction decks render |

Each layer composes the one below; none redefines a lower one.

## Pairing, in essence

The concrete payload, validation, persistence, and CLI contract behind this section is owned by [07-pairing.md](07-pairing.md).

- SM-7. Pairing is exactly two manual copies: a command deck→worker, then connect info worker→deck.
- SM-8. Public keys are not secrets; copying them between machines the user controls is the authentication.
- SM-9. Pairing makes each side save the other's identity key at their first authenticated connection, per [07-pairing-invite.md](07-pairing-invite.md).
- SM-10. The pinned set is the node's full trust database; a node connects only to pinned peers and to the one peer of a pairing in progress.
- SM-11. Connections authenticate purely by pinned keys; the handshake check is owned by [02-reliable.md](02-reliable.md).
- SM-12. Setup needs no open ports, copied SSH keys, or manual forwarding.
- SM-25. The deck is always the dialer: workers never initiate connections to decks, and the worker needs no deck chains; an empty worker-side deck pin is inbound-only, not a dial candidate set.
- SM-26. Both manual copy directions use the versioned JSON peer payload owned by [07-pairing.md](07-pairing.md).
- SM-27. Payload validation is owned by [07-pairing.md](07-pairing.md), and pinning and the `config.toml` peer schema by [07-pairing-config.md](07-pairing-config.md).
- SM-28. The pairing CLI contract is owned by [07-pairing.md](07-pairing.md).
- SM-29. The pinned-peer set persists in the node's `config.toml` per [07-pairing-config.md](07-pairing-config.md).
- SM-30. Runtime-learned chain updates are connectivity state and never rewrite the pinned pairing entry.
- SM-31. Node role, advertised chains, and the pinned-peer set come from `config.toml` per [07-pairing-config.md](07-pairing-config.md), and a running node takes only the live changes of PAIR-52.

## A session's lifecycle

```mermaid
sequenceDiagram
    deck->>latticed: connect — relay or direct per connectivity
    deck->>latticed: open app instance, attach — actions
    latticed->>latticed-proc: spawn shell
    latticed-proc->>latticed: output, exit
    latticed->>deck: snapshot/delta, confirmed state
    Note over deck,latticed: ✕ network drops ✕ — deck keeps last state visible, processes keep running, journals grow
    deck->>latticed: reconnect
    latticed->>deck: journal replay or snapshot, resume exactly
```

- SM-13. `latticed-proc` owns process lifetime; nothing above it can kill a process.
- SM-14. A reconnecting deck resumes via journal replay or snapshot per [04-sync-protocol.md](04-sync-protocol.md).
- SM-15. A worker reboot loses processes; no survival is guaranteed across reboot.

## Apps

An app is one WASM package with two sides: a runner and a viewer.

- SM-16. The runner executes on the worker and owns and mutates the instance's state.
- SM-17. The viewer executes on the deck, renders state, and sends user intent.
- SM-18. Runner state is a typed-delta tree synced owner→replica per [04-sync-protocol.md](04-sync-protocol.md).
- SM-19. User intent travels as rpc calls per [03-rpc.md](03-rpc.md).
- SM-20. v1 ships built-in apps only, and built-ins are trusted.
- SM-21. Each app instance is isolated state; no memory, state, or processes are shared.

Capabilities are host services the runner and viewer use; contracts live in the app_sdk specs, per-app behavior in the apps specs.

| Capability | Contract |
|---|---|
| Files, async fs and app-state, network, settings | app_sdk fs, fs-async, app-state, net, settings |
| Processes, ports, metrics, instance modes, instance directory, packages | app_sdk process, ports, metrics, instance-modes, instance-directory, package-provisioning |
| View tree, surfaces, input, extensions, effects, focus composition | app_sdk view-tree, surfaces, input-events, extensions, effects, focus-composition |

## Glossary
- Capability resource: one manifest-declared level, target, and access tuple guarding a capability operation.
- Permission wrapper: the host layer that checks every capability operation against declared resources before reaching a raw provider.
- Intent stream: the ordered channel carrying one viewer attachment's intents and the worker's replies.

## Logs

Every node component (`latticed`, `latticed-proc`, deck, relay) writes structured logs; the on-disk format, location, and rotation are operational contracts outside core. R6 requires only these local logs; remote worker-log retrieval is post-R6 (SM-23).

- SM-22. Logs persist locally and stay retrievable after restart, including for crash investigation.
- SM-23. Worker logs are retrievable remotely from decks after R6.
- SM-24. Retention and rotation are bounded by code constants.

## Open questions

- TBD: How many workers may one deck hold active sessions with at once?
- Pairing open questions — failure presentation, revocation — are owned by [07-pairing.md](07-pairing.md).
- TBD: How are third-party store apps sandboxed and permissioned?
- TBD: Does a relay have its own keypair identity, or none by design?
- TBD: Can a deck pin another deck (deck-to-deck)?
- TBD: What does a deck observe for in-flight streams when a worker reboots?
