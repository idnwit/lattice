# lattice-quic

QUIC over our own UDP paths: the L1 adapter.

## Responsibilities

- Implement `lattice_transport::Transport` and `Conn` ([`QuicTransport`], [`QuicConn`]) over
  one sans-IO `Node` on `quinn-proto` (D56).
- Drive `lattice-link`'s `NetCore`, which owns the relay registrations and the route of every
  peer. QUIC sees one stable virtual address per peer NodeId (`lattice-link`'s
  `VirtualAddrs`); `Node` picks the path under it.
- Bind TLS 1.3 to the node key.
- Dial a contact by the dial rule ([`QuicTransport::dial_at`]; D54).

Owner specs: `docs/architecture/01-transport.md` › Paths, Connect sequence;
`docs/architecture/10-netcore.md`; `docs/architecture/12-node.md` › Node, Owner
loop, Handles.

Not responsible for:

- Anything above L1. This crate is the only place that names `quinn-proto` types; hosts use
  [`QuicTransport`] through `lattice_transport::Transport`.
- The relay wire format and registration FSM. They live in `lattice-relay-proto`.

## Design

Each node is one sans-IO `Node` over `quinn-proto`, driven by one owner task on one UDP
socket, with no lock (D56).

Two modes:

- **Relay** ([`QuicConfig::new`]): registered at the home relay, pinned or pinned on first
  contact. A peer with an address from [`QuicTransport::add_peer_relay`] is dialed through its
  own relay (an extra registration, D49); others through the home relay. Direct upgrade by
  hole punching lands with ROADMAP M2.5.
- **Direct-only** ([`QuicConfig::direct`], ROADMAP M1.5): plain UDP to addresses from
  [`QuicTransport::add_peer`], no home registration. Binds loopback only.
  [`QuicConfig::direct_lan`] binds any address, for hosts that check every peer themselves
  (the worker's allowlist, M1.6).

[`QuicTransport::dial_at`] dials a contact `udp://<node id>@host:port` by the dial rule (D54):
the own home relay, else a race of an anonymous relay probe and a direct QUIC Initial, both on
the node's socket, in either mode. The host keeps its relay id pins and passes the one for the
contact's `host:port`.

TLS 1.3 is bound to the node key: each side presents its ed25519 NodeId as an RFC 7250 raw
public key. The dialer pins the NodeId it dials; the acceptor requires a client key and
reports it as the peer NodeId. ALPN `lattice/1`.

Key items:

- [`QuicTransport`], [`QuicConn`]: `Transport` / `Conn` implementations.
- [`HomeRelayHandle`]: moves a relay-mode transport to another home relay.
- [`Dialed`], [`DIAL_BUDGET`]: a dial by the dial rule and its budget.
- [`QuicConfig`]: node key, mode (relay or direct-only), bind address.
- [`advertise_ip`]: the local IP a peer reaches us at.

## Modules

Each module uses only the ones below it: `api → owner → node → msg`.

- `api`: the public handles and the dial rule; each call goes to the owner loop.
- `owner`: the tokio owner loop; it builds the channel ends the handles are made of.
- `node`: the sans-IO `Node` over quinn-proto and `lattice-link`'s `NetCore` (registrations,
  peer pings, path liveness; 10-netcore.md, 13-path-control.md) and virtual peer addresses.
- `msg`: commands, replies and signals shared by all of them.

## Usage

```rust,no_run
# async fn run(worker: lattice_key::NodeKey, deck: lattice_key::NodeKey) -> Result<(), Box<dyn std::error::Error>> {
use lattice_quic::{QuicConfig, QuicTransport};
use lattice_transport::Transport;

let bind = "127.0.0.1:0".parse()?;
let worker = QuicTransport::bind(QuicConfig::direct(worker, bind)?).await?;
let deck = QuicTransport::bind(QuicConfig::direct(deck, bind)?).await?;
deck.add_peer(worker.local_id(), worker.local_addr()?).await;
let conn = deck.connect(worker.local_id()).await?;
# Ok(()) }
```

## Errors

- [`ConfigError`]: refused configs (a non-loopback direct-only bind), with a stable
  [`ConfigError::code`].
- Transport operations return `lattice_transport::TransportError`.
