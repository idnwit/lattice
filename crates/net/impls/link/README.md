# `net/impls/link`

Implementations and implementation building blocks for the peer-link and datagram-link contracts.

| Child | Responsibility |
|---|---|
| `crypto` | Noise control-session boundary |
| `hybrid-engine` | Node-wide sans-IO hybrid peer-link engine |
| `hybrid` | Generic wiring from `DatagramIo` plus `HybridEngine` to `PeerLink` |
| `udp` | UDP `DatagramIo` adapter |
| `loopback` | Deterministic in-memory `DatagramIo` adapter |
