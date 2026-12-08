# `lattice-link-crypto`

Noise control-session boundary for the hybrid peer link.

## Responsibilities

- Noise_IK handshake state machines, initiator and responder side.
- Control record sealing/opening, replay protection and session expiry.
- Stable machine-readable error codes for the control-session boundary.

## Not responsible for

- Transport framing beyond control-session inputs/outputs.
- Peer identity verification policy, path selection or relay logic.

## Quick start

The owner composes the boundary and types the hello payload, but every method is a typed placeholder returning `NoiseError::Unimplemented` until Noise_IK lands — compose the boundary, never expect a successful handshake:

```rust
use lattice_link_contract::NodeId;
use lattice_link_crypto::{Hello, NoiseControl, NoiseError};

let node = NodeId::from_bytes([1; 32]);
let hello = Hello::new(node, 1, 1);
let mut noise = NoiseControl;

let err = noise.start_initiator(hello, &[2; 32]).unwrap_err();
assert_eq!(err, NoiseError::Unimplemented);
assert_eq!(err.code(), "noise.unimplemented");
```

## Design

Key types, all re-exported flat from the crate root:

- `Hello` — initiator identity plus anti-replay data (`boot`, `counter`) carried inside Noise message one.
- `NoiseControl` — state machine factory and codec boundary: `start_initiator`, `read_init`, `write_response`, `read_response`.
- `InitiatorHandshake`, `ResponderHandshake`, `ControlSession` — typed handshake and confirmed-session states.
- `NoiseError` — one stable `code()` per failure class.

Data flow: the hybrid engine feeds handshake bytes in and carries frame bytes out opaquely; this crate is the only place that interprets them. See `docs/architecture/01-transport.md` for the link design this boundary serves.

Invariants: error codes never change once shipped; handshake states are typed so messages cannot be read out of order.

## Current limitations

All methods are typed `Unimplemented` placeholders; no cryptography is implemented yet.
