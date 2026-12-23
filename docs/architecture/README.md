# Architecture — Lattice platform

Status: historical pre-greenfield design reference, except where noted below.
Owns: system layering, component boundaries, cross-cutting principles.

> **Read this first.** Documents 01–16 and [decisions.md](decisions.md) are **historical pre-greenfield design reference**: they describe the archived implementation design and are **not normative**. The normative contracts live in [../specs/](../specs/); where an archived document conflicts with the specs, the specs win. The only active greenfield architecture document here is [17-dev-compose.md](17-dev-compose.md). The current connection model is [../specs/core/01-connectivity.md](../specs/core/01-connectivity.md) with its relay and control children; the diagrams below and documents 01, 08, 15, and 16 describe an older one. Exception: D67 in [decisions.md](decisions.md) (GPUI deck renderer) is a current owner decision from 2026-12-13, and the D67-derived GPUI statements in [05-deck.md](05-deck.md), [06-apps.md](06-apps.md), and [10-netcore.md](10-netcore.md) are current too.

## Summary

Lattice has two kinds of nodes: **workers** (run processes) and **decks** (the user's control centers — show and steer workers). v1 decks: macOS and iOS. Web later.
There is no trusted server. Nodes talk end-to-end encrypted over a relay-first P2P transport.
Everything above the transport is a **sync** of signed, append-only streams plus snapshots.
Product features are **apps** on top of a generic platform.

## Principles

1. **E2E always.** Relays and storage peers see only ciphertext and signatures.
2. **Fast first.** UDP/QUIC paths. Relay first so connect is instant; upgrade to direct in the background.
3. **Generic platform, specific apps.** The platform knows processes, streams, and views. It does not know what "claude-code" is.
4. **Never kill user processes.** The process daemon is tiny and frozen. Everything else can restart.
5. **Data over code at the edges.** Layouts and UI trees cross the wire as data. Code runs sandboxed (WASM) where policy allows.
6. **Modular layers.** Each layer exposes the smallest useful API. Higher layers never reach past the layer below.

## Layers

```
┌──────────────────────────────────────────────────────────────────┐
│ L4 Apps        app = runner (worker) + viewer (deck) · instances  │
│                layouts (data) · built-in apps · user/agent apps   │
├──────────────────────────────────────────────────────────────────┤
│ L3 Platform    worker: process host · apps runner                 │
│                deck: view host · layout engine · app host       │
├──────────────────────────────────────────────────────────────────┤
│ L2 Sync        streams: Log · State · Series · Doc  + blobs       │
│                change / snapshot / action · E2E content keys      │
├──────────────────────────────────────────────────────────────────┤
│ L1 Transport   p2p: UDP + relay, relay-first → hole punch          │
│                stream: QUIC (streams + datagrams), id = ed25519    │
└──────────────────────────────────────────────────────────────────┘
```

## Nodes and processes

```
 worker                                         deck (macOS | iOS)          
┌───────────────────────────┐                 ┌──────────────────────────────┐
│ latticed-proc  (frozen)   │                 │ deck core (Rust)           │
│  PTYs, children, ring buf │                 │  transport · sync · app host │
│        ▲ unix socket      │                 │  layout engine               │
│ latticed  (upgradable)    │◀══ QUIC/E2E ══▶ │ view host (native UI)        │
│  VT emu · sync · runner   │   relay|direct  │  renders view trees          │
│  transport · hooks        │                 └──────────────────────────────┘
└───────────────────────────┘          ▲
              ▲                        │  deck ⇄ deck: Doc sync (config, layouts)
              └──── relay + discovery (untrusted) ────┘
```

## Documents

Active greenfield architecture:

| # | Doc | Owns |
|---|---|---|
| 17 | [dev-compose.md](17-dev-compose.md) | Greenfield Docker Compose development topology for relay, worker, and Linux deck harness |

Historical pre-greenfield design reference (not normative — [../specs/](../specs/) win on conflict):

| # | Doc | Owns |
|---|---|---|
| 01 | [transport.md](01-transport.md) | L1: own UDP relay + hole punch, QUIC (quinn-proto, one socket per node), channels |
| 02 | [sync.md](02-sync.md) | L2: stream model, messages, compaction |
| 03 | [identity-security.md](03-identity-security.md) | Keys, device list, content keys, ACL, pairing crypto |
| 04 | [worker.md](04-worker.md) | Process daemon, connectivity daemon, IPC, hooks |
| 05 | [deck.md](05-deck.md) | Deck core, GPUI UI (D67; NSH historical), platforms |
| 06 | [apps.md](06-apps.md) | App model, instances, runner and viewer, create API, restore, manifest, permissions |
| 07 | [layouts.md](07-layouts.md) | Layout data model and generation |
| 08 | [infrastructure.md](08-infrastructure.md) | Relay, discovery, optional ciphertext store |
| 09 | [platform-l1.md](09-platform-l1.md) | Layer 1 crates, skeleton status, contract tests, open TBDs |
| 10 | [netcore.md](10-netcore.md) | L1: `NetCore` (sans-IO connection core), events and actions, fast recovery, deck `Link` |
| 11 | [recovery-scenarios.md](11-recovery-scenarios.md) | Timestamped recovery scenarios and their TTR |
| 12 | [node.md](12-node.md) | L1: sans-IO `Node`, owner loop over quinn-proto, handles, test harness (D56) |
| 13 | [path-control.md](13-path-control.md) | L1: 1 s peer ping, path liveness and RTT, peer health, path selector (D58) |
| 14 | [proc-state.md](14-proc-state.md) | L0 worker: `latticed-proc` state in shared-memory regions, in-place upgrade by `execve` (D60) |
| 15 | [link.md](15-link.md) | L1: `lattice-link` and `lattice-quic` boundary, link API and handle, QUIC over link peers, one owner, edges, steps (D64) |
| 16 | [link-handshake.md](16-link-handshake.md) | L1: Noise_IK link handshake as WireGuard (`mac1`, `mac2`, cookies), session records, link peers, admission, relay-first dial flow (D64) |
| — | [decisions.md](decisions.md) | Decision log and open questions |

## Naming

The user-facing word "terminal" already means a PTY view. The user's control-center devices are called **decks** in all docs (command deck). Alternatives considered: helm, cockpit, station.
