# Reliable

Status: draft
Owns: authenticated, encrypted, ordered byte streams between two peers, as one QUIC connection per peer pair.

Abstract: Reliable turns connectivity's lossy datagram service into ordered, reliable, encrypted streams. It runs standard QUIC over connectivity's virtual UDP transport. One connection per peer pair survives all path switching below, because connectivity never changes a peer's virtual address.

Peer identity is owned by connectivity: a peer is a keypair, and `peer_id` encodes the public key. This layer owns only the certificate check during the QUIC handshake.

Upward it exposes connect/accept by `peer_id` and stream open/write/read/close/reset. All semantics above the byte-stream level belong to the layer above and are out of scope here.

```mermaid
flowchart TB
    up["upward contract:<br/>connect/accept(peer_id)<br/>stream open/write/read/close/reset"]
    quic["THIS SPEC: QUIC (TLS 1.3, mux streams)"]
    vsock["virtual UDP socket<br/>keyed by peer_id"]
    conn["connectivity — 01-connectivity.md:<br/>send/recv datagrams,<br/>unreliable, lossy, unordered"]
    up --- quic
    quic --- vsock
    vsock --- conn
```

- RL-1: Exactly one QUIC connection exists per peer pair at any time.
- RL-2: The connection never migrates, because connectivity presents a stable virtual address per peer.
- RL-3: TLS 1.3 with mutual authentication is mandatory; no plaintext mode and no anonymous connections exist.
- RL-4: The TLS certificate carries the peer's identity public key, which connectivity owns.
- RL-5: The handshake fails unless the certificate public key matches the `peer_id` encoding defined by connectivity.
- RL-6: All bytes on a stream are ordered, reliable, and encrypted; loss and retransmission are invisible upward.
- RL-7: This layer owns stream lifecycle only: open, write, read, close, reset.
- RL-8: When both peers dial each other simultaneously, both connections complete the handshake before resolution.
- RL-9: The peer with the lexically smaller `peer_id` keeps its outbound connection; the larger `peer_id` closes its outbound duplicate and uses the inbound one.

Trust in identity keys is established elsewhere; see the pairing spec (planned).

## Virtual socket mapping

QUIC expects a UDP socket: `(remote addr, datagrams)`. Mapping:

| QUIC expectation | Virtual socket provides |
|---|---|
| one remote address per peer | `peer_id` as the fixed remote address |
| send datagram to addr | connectivity send keyed by `peer_id` |
| receive datagram from addr | connectivity recv filtered by `peer_id` |
| address stable for connection lifetime | virtual address unchanged by path switches |

The demux keyed by `peer_id` relies on connectivity never misattributing a datagram's source peer; see 01-connectivity.md.

Implementation note: built on the `quinn` crate with a custom `AsyncUdpSocket` over connectivity.

## MTU

- RL-10: quinn's max UDP payload is pinned to connectivity's `MAX_DATAGRAM`, and PMTUD is disabled.
- RL-11: `MAX_DATAGRAM` must be at least 1200 bytes so QUIC Initial datagrams always fit; the value itself is a code const owned by connectivity.

## Authentication handshake

```mermaid
sequenceDiagram
    participant A as Initiator
    participant B as Acceptor
    A->>B: QUIC handshake (TLS 1.3)
    B->>A: identity-key certificate
    A->>B: identity-key certificate
    Note over A,B: each side verifies cert key matches expected peer_id encoding
```

## Connection lifecycle

| Event | Behavior |
|---|---|
| first connect/accept to a peer | create the single connection |
| connection exists | reuse it for all streams |
| handshake auth failure | error `Auth`; no retry with same credentials |
| peer unreachable | error `Unreachable` |
| connection drop | dialer re-dials every `REDIAL_INTERVAL` |

- RL-12: Connections are long-lived; QUIC keep-alive is enabled so idle connections survive.
- RL-13: When a connection drops, the dialer side re-dials; no other retry logic exists.
- RL-14: Errors at this layer are exactly two kinds: handshake authentication failure (`Auth`) and unreachable peer (`Unreachable`).
- RL-15: An authenticated peer that cannot complete the QUIC handshake reports `Unreachable`, not a new error kind.
- RL-16: Concurrent stream count is bounded by `MAX_STREAMS`, enforced via QUIC's own stream limits.

Decision: v1 accepts that spoofed QUIC Initials are trivially injectable; no pre-QUIC gate exists.

## Stream semantics

| Operation | Guarantee |
|---|---|
| open bidirectional stream | independent of other streams; no cross-stream ordering |
| write/read | ordered, reliable bytes within the stream |
| close | graceful finish; buffered bytes delivered |
| reset | immediate teardown; unsent bytes dropped |

## Invariants

| Invariant | Check |
|---|---|
| INV-RL-1: one connection per peer pair, no migration ever | TBD: which test proves path switching leaves the connection intact? |
| INV-RL-2: no byte leaves or enters this layer unencrypted | TBD: which test proves it? |
| INV-RL-3: a connection exists only after mutual `peer_id` cert verification | TBD: which test proves it? |

## Constants

| Name | Meaning | Value |
|---|---|---|
| `HANDSHAKE_TIMEOUT` | max time for the QUIC/TLS handshake | code const |
| `REDIAL_INTERVAL` | cadence of re-dial attempts after a connection drop | code const |
| `MAX_STREAMS` | max concurrent streams per connection | code const |

## Open questions

- TBD: pre-QUIC DoS gate — rate limit, retry token, or allowlist enforcement point?
