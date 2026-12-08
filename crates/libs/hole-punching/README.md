# `lattice-hole-punching`

Sans-IO NAT candidate probing for one target peer.

## Responsibilities

- Owns candidate state, probe datagram shape, exact token matching, timeout transitions and RTT measurement.

## Not responsible for

- Node identity, relay routing, Noise authentication or sockets.
- Sending or receiving real datagrams; the caller owns all I/O.

## Design

Key types:

| Type | Role |
|---|---|
| `PunchEngine` | Sans-IO state machine over the candidate set |
| `PunchInput` | `SetCandidates`, `Datagram`, `Tick`, `NetworkChanged` |
| `PunchOutput` | `Send`, `Forward`, `CandidateUp`, `CandidateDown` |
| `CandidateState` | `New`, `Probing`, `Up`, `Down` |

Data flow:

1. The driver feeds `SetCandidates`; the engine emits one probe `Send` per candidate.
2. Incoming datagrams matching the probe shape get replies or validate candidates.
3. Non-probe datagrams come back as `Forward` for the next protocol layer.
4. `Tick` probes time out candidates after 3 s without a matching reply.

Invariants:

- The engine performs no I/O and never blocks; all time enters as inputs.
- A candidate goes `Up` only on a reply carrying its exact outstanding token.
- Probe tokens derive from caller-provided entropy via splitmix64.
- The probe wire shape is 9 bytes: 1 kind byte plus an 8-byte big-endian token.

## Quick start

```rust
use lattice_hole_punching::{PunchEngine, PunchInput, PunchOutput};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let candidate = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7_000);
let mut engine = PunchEngine::with_entropy(0x7075_e5f1_a55e_42d9);

// Feed the authenticated candidate set; the engine emits one probe per candidate.
let out = engine.handle(PunchInput::SetCandidates {
    candidates: vec![candidate],
    now: Duration::ZERO,
});
assert!(matches!(out[0], PunchOutput::Send { .. }));

// Replaying that probe back as a reply validates the candidate.
let PunchOutput::Send { bytes, .. } = &out[0] else { panic!("probe") };
let mut reply = bytes.clone();
reply[0] = 0x02; // probe reply kind
let out = engine.handle(PunchInput::Datagram {
    src: candidate,
    bytes: reply,
    now: Duration::from_millis(25),
});
assert!(matches!(out[0], PunchOutput::CandidateUp { .. }));
```

## Current limitations

- Walking-skeleton profile: no retransmission or probe budget policy.
- `New` and `NetworkChanged` are placeholders without behavior yet.
- Production use must seed `with_entropy` with fresh randomness.
