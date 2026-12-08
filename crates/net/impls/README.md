# `net/impls`

Network capability implementations. Children are grouped first by capability (`relay`, `link`, `reliable`) and then by mechanism (`udp`, `hybrid`, `quic`).

| Child | Responsibility |
|---|---|
| `relay` | Relay server implementations |
| `link` | Peer-link and datagram-link implementations |
| `reliable` | Reliable transport implementations |
