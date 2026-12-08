# `lattice-link-hybrid`

Generic `DatagramIo` to `PeerLink` wiring.

## Responsibilities

- The thin owner-side pump between raw datagram events and `HybridEngine` outputs.
- Backpressure on outbound transmits and a bounded upward output queue.
- Implementing the `PeerLink` contract over any `DatagramIo`.

## Not responsible for

- Path selection, crypto interpretation or QUIC.
- Owning sockets or the reactor; the owner drives `handle`/`poll_output`.

## Quick start

```rust
use lattice_hybrid_engine::{HybridConfig, HybridEngine};
use lattice_link_contract::{Contact, LinkInput, LinkOutput, NodeId, PeerLink};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_loopback::LoopbackNetwork;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7400);
let relay: SocketAddr = "127.0.0.1:7401".parse().unwrap();

// Compose any `DatagramIo` (loopback here, UDP later) with the sans-IO engine.
let mut network = LoopbackNetwork::new(8);
let io = network.bind(addr, 8);
let node = NodeId::from_bytes([1; 32]);
let engine = HybridEngine::new(node, HybridConfig { relay });
let mut link = LinkHybrid::new(io, engine);

// `PeerLink` surface: open is optimistic, completions arrive via poll_output.
let peer = NodeId::from_bytes([2; 32]);
link.open(Duration::ZERO, 0, peer, Contact::Auto).unwrap();
link.handle(Duration::ZERO, 0, LinkInput::IoReady);
assert!(matches!(link.poll_output(), Some(LinkOutput::Dial { .. })));
assert!(matches!(link.poll_output(), Some(LinkOutput::Status { .. })));
```

## Design

One type: `LinkHybrid<D: DatagramIo>`, re-exported flat from the crate root. Internally split into the wiring/plumbing (`link.rs`: construction, accessors, the pump) and the `PeerLink` contract surface (`peer_link.rs`).

Data flow per pump cycle:

1. Flush pending transmits into the raw link; re-queue on `WouldBlock` (bounded at 64).
2. Drain raw datagram events into the engine as `HybridInput`.
3. Drain engine outputs: `Transmit` goes to the wire, everything else goes upward as `LinkOutput` (bounded at 256, excess dropped).

Invariants: the engine never touches I/O directly; every byte in or out passes this pump. I/O errors surface once as `LinkError::Io`/`LinkOutput::Error`, they never panic.

## Current limitations

Composition crate used by loopback tests now and by the UDP adapter later. Cross-crate end-to-end coverage lives in `tests/e2e_loopback.rs`.
