# `net`

Network domain. Root folders expose capabilities and shared domain protocols; implementations live under `impls/`.

| Child | Responsibility |
|---|---|
| `link` | Raw `DatagramIo` and authenticated-peer `PeerLink` contracts |
| `reliable` | Reliable connection and stream contracts |
| `relay` | Shared sans-IO relay wire codec plus client/server engines |
| `impls` | Network implementations grouped by capability and mechanism |

The current implementation is a walking skeleton. It proves composition and relayed loopback wiring; Noise authentication, real NAT traversal and QUIC streams are pending.
