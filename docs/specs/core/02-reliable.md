# Reliable

Status: draft
Owns: authenticated, encrypted, ordered byte streams between two peers, as one QUIC connection per peer pair.

Abstract: Reliable turns connectivity's lossy datagram service into ordered, reliable, encrypted streams by running standard QUIC over connectivity's virtual UDP transport. One connection per peer pair survives all path switching below because connectivity never changes a peer's virtual address. Connectivity authenticates its own control metadata and admits payload only for an attributed peer; QUIC TLS remains the data-plane authentication and encryption layer.

Peer identity is owned by connectivity: a peer is a keypair, and `peer_id` encodes the public key. This layer owns only the identity-key check during the QUIC handshake. Upward it exposes connect/accept by `peer_id` and stream open/write/read/close/reset; all semantics above the byte-stream level belong to the layer above.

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
- RL-4: Every connection is authenticated purely by peer keypairs; no tokens, bearer secrets, or other credentials exist at any layer.
- RL-5: TLS carries the peer's identity public key as an RFC 7250 raw ed25519 public key; no X.509 certificates, CA chains, or certificate authorities exist.
- RL-6: The handshake fails with `Auth` unless the raw public key matches the `peer_id` encoding defined by connectivity.
- RL-7: The handshake completes and a connection stays open only while the remote `peer_id` is in the local node's pinned-peer set, so unpinning closes any active connection and connectivity drops unpinned peer payload.
- RL-8: All bytes on a stream are ordered, reliable, and encrypted; loss and retransmission are invisible upward.
- RL-9: This layer owns stream lifecycle only: open, write, read, close, reset.
- RL-10: When both peers dial each other simultaneously, both connections complete the handshake before resolution.
- RL-11: The peer with the lexically smaller `peer_id` keeps its outbound connection; the larger `peer_id` closes its outbound duplicate and uses the inbound one.
- RL-28: When a second connection from the same dialer completes its handshake, the newer one replaces the older one.

Pinning of identity keys is established by the pairing exchange; see the pairing section of [06-system-model.md](06-system-model.md).

## Virtual socket mapping

| QUIC expectation | Virtual socket provides |
|---|---|
| one remote address per peer | `peer_id` as the fixed remote address |
| send datagram to addr | connectivity send keyed by `peer_id` |
| receive datagram from addr | connectivity recv filtered by `peer_id` |
| address stable for connection lifetime | virtual address unchanged by path switches |

The demux keyed by `peer_id` relies on connectivity never misattributing a datagram's source peer; see 01-connectivity.md. Implementation note: built on `quinn-proto` inside the transport owner loop over connectivity, not on the runtime-owning async `quinn` facade.

## MTU

- RL-12: quinn's max UDP payload is pinned to connectivity's `MAX_DATAGRAM`, and PMTUD is disabled.
- RL-13: `MAX_DATAGRAM` must be at least 1200 bytes so QUIC Initial datagrams always fit; the value itself is a code const owned by connectivity.

## Authentication handshake

```mermaid
sequenceDiagram
    participant A as Initiator
    participant B as Acceptor
    A->>B: QUIC handshake (TLS 1.3, RFC 7250 raw ed25519 keys both ways)
    Note over A,B: each side verifies the raw key matches peer_id encoding and the peer is pinned
```

## Connection lifecycle

| Event | Behavior |
|---|---|
| first connect/accept to a peer | create the single connection |
| connection exists | reuse it for all streams |
| handshake auth failure | error `Auth`; no retry with same credentials |
| peer unreachable or connection drop | error `Unreachable`; dialer re-dials every `REDIAL_INTERVAL` |

- RL-14: Connections are long-lived; QUIC keep-alive is enabled so idle connections survive.
- RL-15: When a dialed connection drops or a dial fails `Unreachable`, the dialer side re-dials; no other retry logic exists.
- RL-16: Connection-establishment failure classes at this layer are exactly two kinds: handshake authentication failure (`Auth`) and unreachable peer (`Unreachable`); stream and lifecycle operations may additionally surface the operational errors `Closed`, `Refused`, and `Io`.
- RL-17: An authenticated peer that cannot complete the QUIC handshake reports `Unreachable`, not a new error kind.
- RL-18: Concurrent stream count is bounded by `MAX_STREAMS`, enforced via QUIC's own stream limits.
- RL-19: When the simultaneous-dial resolution of RL-10 and RL-11 closes one of the two connections, every stream open on the closed connection is reset and its caller observes failure per the failure semantics of the layer above.
- RL-20: A handshake that does not complete within `HANDSHAKE_TIMEOUT` fails as `Unreachable`.
- RL-21: This layer never gates dialing on connectivity's `state(peer_id)`; reachability emerges from datagram delivery, and `HANDSHAKE_TIMEOUT` is the failure detector.
- RL-22: QUIC packets satisfy connectivity's upper-payload first-byte classification through the QUIC fixed bit, with no additional connectivity tag on payload datagrams.
- RL-23: The TLS ALPN is exactly `lattice/1`; a handshake offering any other ALPN fails.
- RL-24: `connect` to the local node's own identity fails immediately with `Refused`, without network traffic.
- RL-25: When shutdown begins, pending connect and accept operations fail with `Closed`.
- RL-26: Re-dialing a peer stops when the local side closes its connection, a dial fails `Auth`, the peer is unpinned, or shutdown begins.
- RL-27: `connect` to a peer under re-dial waits for the re-dialed connection, or the one a simultaneous-dial resolution keeps, and never starts a dial of its own, while a `connect` issued during the first dial shares that dial's outcome.

Decision: connectivity drops upper-layer payload before control-session confirmation because peer attribution and path ownership belong to connectivity. This is not a replacement for QUIC authentication: TLS still verifies the peer key and pinned set before any stream opens. Residual exposure before QUIC authentication is bounded to ciphertext admission and crypto-CPU cost.

## Stream semantics

| Operation | Guarantee |
|---|---|
| open bidirectional stream | independent of other streams; no cross-stream ordering |
| write/read | ordered, reliable bytes within the stream; a dropped pending read consumes no bytes |
| close | graceful finish; buffered bytes delivered |
| reset | immediate teardown; unsent bytes dropped |

## Invariants

| Invariant | Check |
|---|---|
| INV-RL-1: one connection per peer pair, no migration ever | `quic_connection_and_streams_survive_relay_to_direct_path_switch` in the hybrid real-link integration tests proves the connection and streams survive path switching |
| INV-RL-2: no byte leaves or enters this layer unencrypted | TBD: which test proves it? |
| INV-RL-3: a connection exists only after mutual `peer_id` raw-key verification and pinned-set membership | raw-key equality is proven by reliable e2e authentication tests; pinned-set exclusion is proven by connectivity unpinned-peer tests |

## Constants

| Name | Meaning | Value |
|---|---|---|
| `HANDSHAKE_TIMEOUT` | max time for the QUIC/TLS handshake | code const |
| `REDIAL_INTERVAL` | cadence of re-dial attempts after a drop or an `Unreachable` dial | code const |
| `MAX_STREAMS` | max concurrent streams per connection | code const |
| `ALPN` | TLS application-layer protocol selector | `lattice/1` |
| `KEEPALIVE_INTERVAL` | QUIC keep-alive cadence for idle connections | code const |
| `IDLE_TIMEOUT` | QUIC max idle time before a connection drops | code const |

Inbound handshake size and rate caps are implementation hardening, not protocol semantics, and are out of scope for this spec.

## Open questions

- TBD: pre-QUIC DoS rate limiting — pinned-set rejection at handshake bounds exposure to crypto-CPU cost, but is a further gate needed?
