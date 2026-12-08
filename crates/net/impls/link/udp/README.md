# `lattice-link-udp`

UDP raw datagram adapter.

## Responsibilities

- Implements nonblocking `DatagramIo` over `std::net::UdpSocket`.

## Not responsible for

- Peers, sessions, relay semantics or path selection.
- Reactor integration; the driver polls `try_recv` and `try_send`.

## Design

Key types:

| Type | Role |
|---|---|
| `UdpIo` | Owns one bound nonblocking UDP socket |

Data flow:

1. `UdpIo::bind` opens the socket in nonblocking mode and records the local address.
2. `try_recv` polls one datagram; `WouldBlock` maps to `None`.
3. `try_send` writes one datagram; `WouldBlock` maps to `SendOutcome::WouldBlock`.

Invariants:

- The socket never blocks; every OS error maps to `LinkIoError::Io` by kind.
- The receive buffer is 65,535 bytes, the maximum UDP payload size.

## Quick start

```rust
use bytes::Bytes;
use lattice_link_contract::{DatagramIo, SendOutcome, Transmit};
use lattice_link_udp::UdpIo;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
let mut io = UdpIo::bind(bind).expect("bind");

// UDP accepts the datagram immediately; the driver polls for input.
let transmit = Transmit::new(io.local_addr(), Bytes::from_static(b"ping"));
assert_eq!(io.try_send(&transmit).expect("send"), SendOutcome::Sent);
```

## Current limitations

- Synchronous nonblocking only; asynchronous `SendFailed` and `Writable` events are pending.
- One datagram per poll; no batching.
