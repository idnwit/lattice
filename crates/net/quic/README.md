# lattice-quic

QUIC over our own UDP paths: the L1 adapter.

## Responsibilities

- Implement `lattice_transport::Transport` and `Conn` ([`QuicTransport`], [`QuicConn`]) over
  one sans-IO `Node` on `quinn-proto` (D56).
- Run QUIC only over link peers: every datagram read goes through `lattice-link`'s
  `LinkCore`, and every QUIC datagram goes out through `LinkCore::send` (15-link.md, rules
  15–19).
- Bind TLS 1.3 to the node key, and close a connection whose TLS key is not its link peer
  (rule 16).

Owner specs: `docs/architecture/15-link.md`; `docs/architecture/01-transport.md`;
`docs/architecture/12-node.md` › Node, Owner loop, Handles.

Not responsible for:

- Anything above L1. This crate is the only place that names `quinn-proto` types; hosts use
  [`QuicTransport`] through `lattice_transport::Transport`.
- Reaching a peer, relay registrations, sessions and pings. They live in `lattice-link`:
  hosts call `LinkHandle::reach`, then `Transport::connect` (rule 19).

## Design

Each node is one sans-IO `Node` over `quinn-proto`, driven by one owner task on one UDP
socket, with no lock (D56). `lattice_link::bind` binds the socket for a `LinkConfig` and
returns its parts and the `LinkHandle`; [`QuicTransport::start`] runs the node on the parts
(15-link.md › Handle). The owner task drains the handle's requests (`reach`, the home relay,
`trust`) into the `LinkCore` and writes its status watches.

QUIC sees one virtual address per link peer (`PeerAddr`). `connect` dials the peer's
session; with no session it fails at once with `transport.unreachable` (rule 19). Endpoint
answers, such as a stateless reset, go back to the `PeerAddr` through the link. A datagram
from outside a link session never reaches quinn-proto.

TLS 1.3 is bound to the node key: each side presents its ed25519 NodeId as an RFC 7250 raw
public key. The dialer pins the NodeId it dials; the acceptor requires a client key and
closes when it is not the link peer's NodeId (rule 16). ALPN `lattice/1`.

The stateless reset key and the connection ID key are derived from the node key (12-node.md,
rules 15 and 24). A restarted node then resets its peers' old connections.

Key items:

- [`QuicTransport`], [`QuicConn`]: `Transport` / `Conn` implementations.

## Modules

Each module uses only the ones below it: `api → owner → node → msg`.

- `api`: the public handles; each call goes to the owner loop.
- `owner`: the tokio owner loop; it builds the channel ends the handles are made of.
- `node`: the sans-IO `Node` over quinn-proto and `lattice-link`'s `LinkCore`.
- `msg`: commands, replies and signals shared by all of them.

## Usage

```rust,no_run
# async fn run(worker: lattice_key::NodeKey, deck: lattice_key::NodeKey) -> Result<(), Box<dyn std::error::Error>> {
use lattice_link::LinkConfig;
use lattice_quic::QuicTransport;
use lattice_transport::Transport;

let bind = "127.0.0.1:0".parse()?;
let (parts, worker_link) = lattice_link::bind(LinkConfig::direct(worker, bind)?).await?;
let worker = QuicTransport::start(parts)?;
let (parts, deck_link) = lattice_link::bind(LinkConfig::direct(deck, bind)?).await?;
let deck = QuicTransport::start(parts)?;
deck_link.reach(worker.local_id(), worker_link.local_addr(), None).await?;
let conn = deck.connect(worker.local_id()).await?;
# Ok(()) }
```

## Errors

Transport operations return `lattice_transport::TransportError`.
