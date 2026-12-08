# `lattice-reliable-quic`

QUIC reliable transport boundary.

## Responsibilities

- Implements the reliable transport contract over any `PeerLink`.

## Not responsible for

- UDP, relay, candidates or hole punching; those live below the `PeerLink` boundary.

## Design

Key types:

| Type | Role |
|---|---|
| `ReliableQuic<L>` | Transport shell owning one authenticated peer link |
| `QuicConn` | Connection implementing the reliable connection contract |
| `QuicSendStream` / `QuicRecvStream` | Stream halves of one connection |

Data flow:

1. The composition root constructs `ReliableQuic` over a concrete `PeerLink`.
2. The shell exposes the link through `link`, `link_mut` and `into_link` for the single owner driver.
3. `connect` and `accept` produce `QuicConn`; connections open streams and datagrams.

Invariants:

- The shell never knows whether its link is UDP-backed or loopback-backed.
- `local_id` always delegates to the owned peer link.

## Interface

The QUIC state machine is still a typed placeholder. The only real usage today is composition: handing any authenticated `PeerLink` to the shell and driving it as the single owner. The hidden stub below stands in for a concrete link implementation.

```rust
# use lattice_link_contract::{CallId, Contact, LinkError, LinkOutput, PeerLink};
# struct StubLink;
# impl PeerLink for StubLink {
#     fn local_id(&self) -> NodeId { NodeId::from_bytes([5; 32]) }
#     fn handle(&mut self, _: Duration, _: u64, _: LinkInput) {}
#     fn poll_output(&mut self) -> Option<LinkOutput> { None }
#     fn open(&mut self, _: Duration, _: u64, _: NodeId, _: Contact) -> Result<CallId, LinkError> {
#         Ok(CallId::new(1))
#     }
#     fn send(&mut self, _: Duration, _: u64, _: NodeId, _: &[u8]) -> Result<(), LinkError> {
#         Ok(())
#     }
#     fn deadline(&self) -> Option<Duration> { None }
# }
use lattice_link_contract::{LinkInput, NodeId};
use lattice_reliable_contract::ReliableTransport;
use lattice_reliable_quic::ReliableQuic;
use std::time::Duration;

let mut transport = ReliableQuic::new(StubLink);
transport.link_mut().handle(Duration::ZERO, 0, LinkInput::IoReady);
assert_eq!(transport.local_id(), NodeId::from_bytes([5; 32]));
let _link = transport.into_link();
```

`connect`, `accept` and all stream operations return `ReliableError::Unimplemented` until QUIC lands.

## Current limitations

- QUIC is intentionally unimplemented; the type currently proves composition and returns typed `Unimplemented` errors.
- `QuicConn::remote_id` returns a zero placeholder `NodeId`.
