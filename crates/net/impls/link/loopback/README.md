# `lattice-link-loopback`

Deterministic in-memory datagram network.

## Responsibilities

- Implements bounded nonblocking `DatagramIo` endpoints for tests.
- Routes queued packets between endpoints only when the test pumps the network.

## Not responsible for

- Loss, reordering, NAT or timing models; tests drive those cases explicitly.
- Real sockets, threads or async runtimes.

## Design

Key types:

| Type | Role |
|---|---|
| `LoopbackNetwork` | Owns the router queue and the endpoint table |
| `LoopbackIo` | One endpoint's nonblocking `DatagramIo` link |

Data flow:

1. `LoopbackNetwork::bind` registers one endpoint and returns its `LoopbackIo`.
2. `try_send` enqueues a packet into the network queue; `Full` maps to `WouldBlock`.
3. `pump` moves queued packets into destination inboxes and returns the count.
4. `try_recv` drains the endpoint inbox; a disconnected queue maps to `Closed`.

Invariants:

- Delivery is deterministic: nothing moves unless `pump` runs.
- All queues are bounded by caller-chosen capacities.
- Packets to unbound endpoints are dropped during `pump`.

## Quick start

```rust
use bytes::Bytes;
use lattice_link_contract::{DatagramEvent, DatagramIo, Transmit};
use lattice_link_loopback::LoopbackNetwork;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

let mut network = LoopbackNetwork::new(8);
let addr_a = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4_001);
let addr_b = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4_002);
let mut a = network.bind(addr_a, 8);
let mut b = network.bind(addr_b, 8);

// Nothing moves until the test pumps the network.
a.try_send(&Transmit::new(addr_b, Bytes::from_static(b"ping"))).expect("send");
assert_eq!(network.pump(), 1);
match b.try_recv().expect("recv") {
    Some(DatagramEvent::Datagram { from, bytes }) => {
        assert_eq!(from, addr_a);
        assert_eq!(bytes, Bytes::from_static(b"ping"));
    }
    other => panic!("expected datagram, got {other:?}"),
}
```

## Current limitations

- Used by end-to-end relay/hybrid wiring tests.
- No loss, reorder or delay injection hooks yet.
