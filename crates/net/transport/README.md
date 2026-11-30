# lattice-transport

L1 transport contract: how two nodes connect, as seen from above L1.

## Responsibilities

- Define the L1 boundary as traits: [`Transport`] dials and accepts connections by
  `NodeId`; [`Conn`] opens bi streams and sends datagrams over one connection.
- Define the data the deck shows about a link and a relay: [`PathInfo`], [`LinkStatus`],
  [`RelayStatus`].
- Define the errors and close reasons every implementation reports.

Owner spec: `docs/architecture/01-transport.md` › Transport trait.

Not responsible for:

- Any implementation or I/O. `lattice-quic` implements the traits over a sans-IO node on
  quinn-proto (`docs/architecture/12-node.md`).
- `quinn` types. Nothing above L1 imports them. Hosts (`lattice-worker`, `lattice-deck-core`)
  use only the traits here.

## Design

- [`Transport`], [`Conn`], [`SendStream`], [`RecvStream`]: the L1 boundary. `Arc<T>` is a
  [`Transport`] too: one owner serves while another dials (D53).
- One connection per peer pair (D4). [`Transport::connect`] opens or reuses it, relay first.
  Dropping a [`Conn`] does not close it; [`Conn::close`] does, for every handle.
- [`CloseReason`]: why a node closes a connection on purpose. `Refused` reaches the peer as
  [`TransportError::Refused`]; `Done` as [`TransportError::Closed`].
- [`Transport::shutdown`] closes every connection and waits until each peer was told. Call it
  before the process exits.
- [`Transport::network_changed`]: the host saw an OS network change or a wake. It never blocks
  (`docs/architecture/10-netcore.md` › Contract).
- [`PathInfo`], [`PathKind`]: path and RTT. `Display` prints `direct · 18ms` / `relay · 64ms`.
- [`LinkStatus`]: path and health of one connection, from [`Conn::status_changed`] (D55).
- [`HomeRelay`]: where a node registers, with or without a pinned relay id.
- [`RelayStatus`], [`Registration`], [`RelayError`]: how one relay registration stands
  (`docs/specs/02-connectivity.md` › Relay status).

## Usage

```rust,no_run
use lattice_transport::{Conn, Transport};

async fn ping<T: Transport>(t: &T, peer: lattice_key::NodeId) -> Result<(), lattice_transport::TransportError> {
    let conn = t.connect(peer).await?;
    let _path = conn.path(); // "relay · 64ms" until the direct path validates
    Ok(())
}
```

## Errors

[`TransportError`] never holds peer bytes. Each variant has a stable [`TransportError::code`]
(`transport.unreachable`, `relay.id_mismatch`, ...). [`RelayError`] has [`RelayError::code`].
After [`Conn::status_changed`] returns `Err`, the connection is over: each later call returns
`Err` at once.
