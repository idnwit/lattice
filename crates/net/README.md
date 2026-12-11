# `net`

Network domain. Root folders expose capabilities and shared domain protocols; implementations live under `impls/`.

| Child | Responsibility |
|---|---|
| `identity` | Node identity keys, validation, and ed25519/X25519 conversion |
| `link` | Raw `DatagramIo` and authenticated-peer `PeerLink` contracts |
| `reliable` | Reliable connection and stream contracts |
| `relay` | Shared sans-IO relay wire codec plus client/server engines |
| `rpc` | Shared RPC framing, channel routing, and method dispatch over reliable streams |
| `impls` | Network implementations grouped by capability and mechanism |

The current implementation composes Noise-authenticated peer links, relayed and direct UDP paths, and QUIC reliable streams. Multi-relay routing remains outside the current implementation.
