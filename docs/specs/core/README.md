# Core specs

Status: draft
Owns: the index and reading order of the core contract stack.

Abstract: core owns everything the system is built on — identity, connectivity, reliable transport, rpc, sync, and the product-wide models. It depends on no other spec layer, and no file here references anything outside `core/`. Read bottom-up in numeric order, or read `06-system-model.md` first for the big picture.

```mermaid
flowchart BT
    rpc[03-rpc] --> reliable[02-reliable]
    reliable --> connectivity[01-connectivity]
    sync[04-sync-protocol] --> rpc
    ui[05-ui-model] --> sync
    system[06-system-model] --> ui
```

## Reading order

| # | Document | Owns |
|---|---|---|
| 01 | [01-connectivity.md](01-connectivity.md) | Peer identity, `peer_id@chain` addressing, datagram service, relay contract, Noise-protected control metadata, hole-punching, path selection, connection states |
| 02 | [02-reliable.md](02-reliable.md) | QUIC over connectivity: authentication, encryption, one connection per peer pair, streams |
| 03 | [03-rpc.md](03-rpc.md) | rpc-call-per-stream, named channels, stream header, close/cancel semantics |
| 04 | [04-sync-protocol.md](04-sync-protocol.md) | Typed-delta state sync: snapshot, journal resume, granular nested ops, corruption-desync |
| 05 | [05-ui-model.md](05-ui-model.md) | Product UI philosophy, shell layout abstraction, interaction principles |
| 06 | [06-system-model.md](06-system-model.md) | Capstone: node organization, pairing, apps, session lifecycle, logs |

## Dependency rules

1. A core file composes only core files with smaller numbers.
2. Core never references `app_sdk/`, `apps/`, `ui/`, or `operations/` — those layers point here.
3. Upper layers link to these contracts; they never restate them.
