# `lattice-link-udp`

UDP raw datagram adapter.

## Responsibilities

- Implements nonblocking `DatagramIo` over one UDP socket.
- Lets the single owner block until the socket has input, a blocked send can resume, a `UdpWake` rings, or a timeout ends (LD-13).
- Caps the datagrams one owner turn receives (LD-25).

## Not responsible for

- Peers, sessions, relay semantics or path selection.
- Deciding timeouts; the owner passes its next timer deadline to `wait`.

## Design

Key types:

| Type | Role |
|---|---|
| `UdpIo` | Owns one bound nonblocking UDP socket and its readiness poller |
| `UdpWake` | Cloneable cross-thread handle that ends the owner's `wait` |

Data flow:

1. `UdpIo::bind` opens the socket in nonblocking mode and registers it for read readiness.
2. `wait(timeout)` starts a turn: it returns at once while the last turn left datagrams unread, else it blocks on the poller. `None` means no timeout.
3. `try_recv` takes one datagram; `WouldBlock`, or a spent turn of `MAX_DATAGRAMS_PER_TURN` (64), maps to `None`.
4. `try_send` writes one datagram; `WouldBlock` maps to `SendOutcome::WouldBlock` and adds write readiness until the next wait sees it.

Invariants:

- The socket never blocks; only `wait` blocks, and every OS error maps to `LinkIoError::Io` by kind.
- An idle socket with no timeout never ends a wait: no datagram, no wake, no return.
- A receive error spends a slot of the turn's cap and keeps the backlog, so datagrams behind it are read next turn; after `MAX_RECV_ERROR_STREAK` (3) consecutive errors the owner waits for fresh readiness, so a failing socket never spins it.
- Write readiness is registered only while a send is blocked, so sends cause no extra wakeups.
- The receive buffer is 65,535 bytes, the maximum UDP payload size.

## Quick start

```rust
use bytes::Bytes;
use lattice_link_contract::{DatagramIo, SendOutcome, Transmit};
use lattice_link_udp::UdpIo;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let bind = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
let mut io = UdpIo::bind(bind).expect("bind");

// UDP accepts the datagram immediately.
let transmit = Transmit::new(io.local_addr(), Bytes::from_static(b"ping"));
assert_eq!(io.try_send(&transmit).expect("send"), SendOutcome::Sent);

// The owner blocks until input, a wake, or its next deadline, then drains.
io.wait(Some(Duration::from_secs(1))).expect("wait");
while io.try_recv().expect("recv").is_some() {}

// Another thread ends the owner's wait, for example on a new command.
io.waker().wake();
io.wait(None).expect("woken");
```

## Current limitations

- Asynchronous `SendFailed` and `Writable` events are pending; write readiness only ends a wait.
- One datagram per poll; no batching.
