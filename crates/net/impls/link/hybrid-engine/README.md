# `lattice-hybrid-engine`

Node-wide sans-IO hybrid peer-link engine.

## Responsibilities

- Peer association state and relay-client orchestration.
- Sans-IO inputs/outputs: datagrams, send failures, timers, network changes.
- Will own Noise sessions, candidate exchange, path selection and timers.

## Not responsible for

- Sockets, tasks, threads or any real I/O.
- QUIC and upper-layer stream logic.

## Quick start

```rust
use lattice_hybrid_engine::{HybridConfig, HybridEngine, HybridInput, HybridOutput};
use lattice_link_contract::{Contact, NodeId};
use std::net::SocketAddr;
use std::time::Duration;

let local = NodeId::from_bytes([1; 32]);
let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
let mut engine = HybridEngine::new(local, HybridConfig { relay });

// Sans-IO in, outputs out: open is optimistic and reports `Connecting`.
let peer = NodeId::from_bytes([2; 32]);
let call = engine.open(peer, Contact::Auto).unwrap();
assert!(matches!(engine.poll_output(), Some(HybridOutput::Transmit(_))));
assert!(matches!(engine.poll_output(), Some(HybridOutput::Dial { .. })));
assert!(matches!(engine.poll_output(), Some(HybridOutput::Status { .. })));

// Timers and network changes arrive as inputs; the skeleton has no deadlines.
engine.handle(HybridInput::Timer { now: Duration::ZERO });
assert_eq!(engine.deadline(), None);
```

## Design

Key types, all re-exported flat from the crate root:

- `HybridEngine` — the sans-IO core. Composes `RelayClientEngine`, `NoiseControl` and `PunchEngine` behind one output queue.
- `HybridConfig` — node-wide configuration (the relay endpoint in the skeleton).
- `HybridInput` / `HybridOutput` — the complete sans-IO event surface.

Data flow: the owner feeds `HybridInput` and upper-layer calls (`open`, `send_payload`) in; the engine emits `HybridOutput` (`Transmit` downward, `Datagram`/`Status`/`Dial` upward) through `poll_output`. Outputs are bounded at 256 entries; excess is dropped.

Invariants: `open` is optimistic — it reports `Connecting`, never a confirmed session. Relayed peer identities are relay-asserted hints, not authenticated identities, until the Noise control session lands. See `docs/architecture/01-transport.md`.

## Current limitations

The walking skeleton forwards through one configured relay only. Noise, punching, path selection, budgets, retransmission, relay acknowledgement and all timers are intentionally pending; `deadline` is always `None`.
