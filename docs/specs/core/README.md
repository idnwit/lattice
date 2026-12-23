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
    pairing[07-pairing] --> system
    pairing --> connectivity
```

## Reading order

| # | Document | Owns |
|---|---|---|
| 01 | [01-connectivity.md](01-connectivity.md) | Peer identity, `peer_id@chain` addressing, datagram service, hole-punching, path selection, connection states |
| 01a | [01-connectivity-control.md](01-connectivity-control.md) | Control plane detail of 01: Noise control-session cryptography, control records, control wire format, session bootstrap |
| 01b | [01-connectivity-relay.md](01-connectivity-relay.md) | Relay detail of 01: worker registration, forwarding by worker tag and client address, bounds |
| 02 | [02-reliable.md](02-reliable.md) | QUIC over connectivity: authentication, encryption, one connection per peer pair, streams |
| 03 | [03-rpc.md](03-rpc.md) | rpc-call-per-stream, named channels, stream header, close/cancel semantics |
| 04 | [04-sync-protocol.md](04-sync-protocol.md) | Typed-delta state sync: channel lifecycle, message model, ordering, failure classes |
| 04a | [04-sync-state.md](04-sync-state.md) | State tree detail of 04: node types, paths, delta ops, schema identity, canonical encoding |
| 04b | [04-sync-resume.md](04-sync-resume.md) | Resume detail of 04: journal, snapshot consistency, replica phases, resync, boundedness |
| 05 | [05-ui-model.md](05-ui-model.md) | Product UI philosophy, shell layout abstraction, interaction principles |
| 06 | [06-system-model.md](06-system-model.md) | Capstone: node organization, pairing, apps, session lifecycle, logs |
| 07 | [07-pairing.md](07-pairing.md) | Concrete pairing contract: peer payload, validation, development CLI, error classes |
| 07a | [07-pairing-config.md](07-pairing-config.md) | Config detail of 07: `config.toml` schema including `[relay]`, data dir, pinned-peer persistence, identity key file |
| 07b | [07-pairing-invite.md](07-pairing-invite.md) | One-time invite, proof of its secret, saving on the first connection, control socket |
| 08 | [08-rpc-testkit.md](08-rpc-testkit.md) | Test-only RPC conformance fixtures and test channel profile |

## Dependency rules

1. A core file composes only core files with smaller numbers; `07-pairing.md` composes 01/02/06, and 06 delegates the pairing contract details to it.
2. Core never references `app_sdk/`, `apps/`, `ui/`, or `operations/` — those layers point here.
3. Upper layers link to these contracts; they never restate them.
