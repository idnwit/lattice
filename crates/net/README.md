# net

Carries E2E-encrypted peer connections, relay first then direct, and the sync wire.

A library composite at L0 tagged `platform` ([BRICKIE.md](../../BRICKIE.md)). The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in net` prints it.

## Responsibilities

- The transport contract that hosts code against: `Transport`, `Conn`, path info, link status.
- The QUIC adapter: one sans-IO node per process over `quinn-proto`, run by one owner task (D56).
- The relay UDP wire and the sans-IO relay engine, shared by the QUIC node and the relay binary.
- The node-to-node sync wire: messages, framing, the pairing invite.

Not responsible for:

- Running a relay process: that is the `relay` binary in [`bins/relay`](../../bins/relay).
- Sync semantics (streams, versions, resume): the hosts in [`hosts`](../hosts/README.md) apply them over the sync wire.
- Node keys and identity: [`common`](../common/README.md) `key`.

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `transport` | [`lattice-transport`](transport/README.md) | `Transport` and `Conn` traits, `PathInfo`, `LinkStatus`. Sans-IO contract |
| `relay-proto` | [`lattice-relay-proto`](relay-proto/README.md) | Relay UDP wire codec, token table, relay engine, client registration, peer ping. Sans-IO |
| `sync-proto` | [`lattice-sync-proto`](sync-proto/README.md) | Sync wire messages (Hello, Subscribe, Change, Action), pairing invite, stream framing. Sans-IO |
| `quic` | [`lattice-quic`](quic/README.md) | Sans-IO `Node` over `quinn-proto` with `NetCore`, one owner task per node; implements `Transport` |

All four are exported; `relay-proto` is exported for the `relay` binary. Inner rules: `quic -> transport` (implements the contract) and `quic -> relay-proto` (registers with relays, wraps packets). The relay binary links only `relay-proto` here, never `sync-proto`, `transport` or `quic` ([.rules/architecture.md](../../.rules/architecture.md) › Forbidden edges).

## Design

- Only `lattice-quic` names `quinn-proto` types; hosts see `Transport` only ([01-transport](../../docs/architecture/01-transport.md)).
- The relay forwards opaque QUIC packets: it never decrypts and never decides who may connect.
- Owner docs: [01-transport](../../docs/architecture/01-transport.md), [02-sync](../../docs/architecture/02-sync.md), [10-netcore](../../docs/architecture/10-netcore.md), [12-node](../../docs/architecture/12-node.md), [13-path-control](../../docs/architecture/13-path-control.md); decisions D56, D57.
