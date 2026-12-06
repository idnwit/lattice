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

Each layer composes the one below; none redefines a lower one.

| Layer | Spec | Gives |
|---|---|---|
| Connectivity | [01-connectivity.md](01-connectivity.md) | Peer identity, datagrams, relay-or-direct, hole-punching |
| Reliable | [02-reliable.md](02-reliable.md) | Authenticated QUIC, one connection per peer pair |
| RPC | [03-rpc.md](03-rpc.md) | rpc-call-per-stream, named channels |
| Sync | [04-sync-protocol.md](04-sync-protocol.md) | Streams syncing state and journals |
| UI model | [05-ui-model.md](05-ui-model.md) | Layout abstraction decks render |

## Pairing, in essence

```mermaid
sequenceDiagram
    user->>worker: lattice pair
    worker->>user: connect info {contact, id, pair-key}
    user->>deck: paste into deck
    deck->>worker: PairRequest+MAC — pinned to worker key
    worker->>worker: verify, save key
    worker->>deck: PairOk — deck saves worker key
```

- SM-7. The user copies connect info from worker to deck; nothing else is manual.
- SM-8. The pair-key is random, single-use, time-bounded, and never crosses the wire.
- SM-9. After pairing, each side stores the other's identity key permanently.
- SM-10. Setup needs no open ports, copied SSH keys, or manual forwarding.

## A session's lifecycle

```mermaid
sequenceDiagram
    deck->>relay: connect
    relay->>latticed: relayed
    Note over deck,latticed: QUIC up, authenticated
    deck->>latticed: open session — actions
    latticed->>latticed-proc: spawn shell
    latticed-proc->>latticed: output, exit
    latticed-proc->>deck: stream deltas, confirmed state
    Note over deck,latticed-proc: ✕ network drops ✕ — deck keeps last state visible, processes keep running, journals grow
    deck->>latticed: reconnect
    latticed-proc->>deck: resync from cursors, resume exactly
```

- SM-11. `latticed-proc` owns process lifetime; nothing above it can kill a process.
- SM-12. A reconnecting deck resumes from stream cursors, not from scratch.
- SM-13. A worker reboot loses processes; no survival is guaranteed across reboot.

## Apps

An app is one WASM package with two sides: a runner and a viewer.

- SM-14. The runner executes on the worker and owns and mutates the instance's state.
- SM-15. The viewer executes on the deck, renders state, and sends user intent.
- SM-16. Runner state is a typed-delta tree synced owner→replica per [04-sync-protocol.md](04-sync-protocol.md).
- SM-17. User intent travels as rpc calls per [03-rpc.md](03-rpc.md).
- SM-18. v1 ships built-in apps only, and built-ins are trusted.
- SM-19. Each app instance is isolated state; no memory, state, or processes are shared.

Capabilities are host services the runner and viewer use; contracts live in `../app_sdk/`, per-app behavior in [../apps/](../apps/).

| Capability | Contract |
|---|---|
| Files, key-value, secrets, settings | [fs](../app_sdk/04-fs.md), [kv](../app_sdk/05-kv.md), [secrets](../app_sdk/07-secrets.md), [settings](../app_sdk/08-settings.md) |
| Processes, ports | [process](../app_sdk/03-process.md), [ports](../app_sdk/06-ports.md) |
| View tree, input events, clipboard, notify | [view-tree](../app_sdk/01-view-tree.md), [input-events](../app_sdk/02-input-events.md), [clipboard](../app_sdk/09-clipboard.md), [notify](../app_sdk/10-notify.md) |

## Logs

Every node component (`latticed`, `latticed-proc`, deck, relay) writes structured logs; exact formats are implementation detail, not spec.

- SM-20. Logs persist locally and stay retrievable after restart, including for crash investigation.
- SM-21. Worker logs are retrievable remotely from decks.
- SM-22. Retention and rotation are bounded by code constants.

## Open questions

- TBD: How many workers may one deck hold active sessions with at once?
- TBD: What does the user see when pairing fails — one error or several?
- TBD: Is pairing revocable per-node, or only by wiping paired state?
- TBD: How are third-party store apps sandboxed and permissioned?
