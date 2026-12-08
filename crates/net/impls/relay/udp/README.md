# `lattice-relay-udp`

Generic relay-server wiring over UDP-style datagram links.

## Responsibilities

- Drives the sans-IO `RelayServerEngine` over any `DatagramIo` implementation.
- `pump` drains all currently available datagrams, decodes frames, feeds them to the engine, and sends the resulting `Transmit` actions.

## Not responsible

- Does not own a socket type, runtime, task, timer, or clock.
- Does not decide forwarding or registration policy; that lives in `lattice-relay`.
- Does not retransmit or queue; a failed or partial send is dropped.

## Design

One type, `RelayServer<D: DatagramIo>`, pairing a caller-provided datagram link with a `RelayServerEngine`. `pump` is the only driver: it loops `try_recv` until empty, skips non-datagram events and undecodable frames, and counts each datagram whose transmit was accepted as `Sent`. The wiring is sans-runtime: the caller decides when and how often to pump.

Invariants:

- Engine state changes only through decoded frames; malformed datagrams never reach the engine.
- `pump` is non-blocking; it returns the count of sent datagrams for the drained batch.

## Quick start

Compose it with any `DatagramIo`; loopback shows the wiring without sockets:

```rust
use lattice_link_contract::{DatagramIo, NodeId, Transmit};
use lattice_link_loopback::LoopbackNetwork;
use lattice_relay::{RelayFrame, RelayServerEngine};
use lattice_relay_udp::RelayServer;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

let endpoint = |port| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
let relay_addr = endpoint(9_000);
let client_addr = endpoint(9_001);

let mut network = LoopbackNetwork::new(8);
let relay_io = network.bind(relay_addr, 8);
let mut client_io = network.bind(client_addr, 8);
let mut server = RelayServer::new(relay_io, RelayServerEngine::<NodeId>::new());

let node = NodeId::from_bytes([7; 32]);
let register = RelayFrame::Register { peer: node }.encode();
client_io.try_send(&Transmit::new(relay_addr, register))?;
network.pump();
server.pump()?;

assert_eq!(server.engine().registration_count(), 1);
# Ok::<(), lattice_link_contract::LinkIoError>(())
```

## Current limitations

The walking skeleton has no registration authentication, expiry or backpressure recovery; send failures are silently dropped.
