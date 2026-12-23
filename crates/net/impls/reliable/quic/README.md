# `lattice-reliable-quic`

QUIC implementation of the reliable transport contract over any authenticated `PeerLink`.

## Responsibilities

- TLS 1.3 mutual authentication with RFC 7250 raw ed25519 public keys and ALPN `lattice/1`.
- Client-side pinning of the dialed `NodeId`, mandatory client keys on the server side, and a post-handshake check that the TLS key equals the peer attributed by `PeerLink`.
- One QUIC connection per peer, simultaneous-dial resolution, replacement of an old connection by a newer one from the same dialer (RL-28), handshake timeout, redial of dropped or `Unreachable` dialer connections (RL-15, RL-26) with connects waiting for the redial (RL-27), orderly streams, finish/reset, connection close and shutdown.
- Fixed-size virtual UDP mapping: each `NodeId` receives one internal virtual `SocketAddr`; QUIC migration and path MTU discovery are disabled.
- Stateless-reset and connection-ID validation keys are stable per node key, while connection-ID nonces are fresh per process.
- Owner-driven sans-IO pumping of commands, link outputs, QUIC events, retransmission timers, redial timers and bounded datagrams.
- Resource hardening: bidirectional streams only (unidirectional streams disabled), per-stream and per-connection receive windows bounded, inbound handshakes capped per peer and endpoint-wide with silent drops.

## Not responsible for

- UDP, relay selection, candidates, hole punching, Noise sessions or peer pinning policy; those live below the `PeerLink` boundary.
- Runtime ownership. The composition root drives monotonic time and link inputs.
- Peer identities above the byte-stream contract.

## Design

Key types:

| Type | Role |
|---|---|
| `ReliableQuic<L>` | single owner object; implements the contract and exposes `drive`, `handle_link_input`, `deadline`, command-activity sleep and link-error observation |
| `ReliableQuicHandle` | cloneable async command facade usable while the owner object is driven |
| `QuicConn` | connection command handle implementing the reliable connection contract |
| `QuicSendStream` / `QuicRecvStream` | stream-half command handles |
| `QuicIdentity` | local `NodeId` plus a raw ed25519 signing closure, normally `NodeKey::sign` |
| `QuicCore<L>` | internal sans-IO owner of the link, `quinn_proto::Endpoint`, connections and virtual addresses |

Data flow:

1. Contract operations send bounded `tokio::sync::mpsc` commands and await `oneshot` replies.
2. Every accepted command and every network change also puts at most one item in a one-slot `std::sync::mpsc::sync_channel` wake signal. `ReliableQuic::wait_for_command_activity` lets the synchronous owner sleep without fixed command latency; a full slot merely coalesces duplicate wakes. An owner that blocks on its own readiness source, such as UDP socket readiness, passes a `WakeFn` to `ReliableQuic::with_identity_and_wake`; the same events ring it too.
3. The owner core is the only mutable state owner. It uses no mutex, cell, or refcounted mutable cell. The one shared atomic is the `network_changed` flag: facades set it, the core drains it once per pump, so a full command channel can never lose or reorder the notification and duplicates are harmless.
4. The owner pumps `PeerLink` outputs into quinn-proto and pumps quinn transmits back into `PeerLink::send`. `LinkOutput::Error` outputs are not hidden: their monotonic count is exposed through `ReliableQuic::link_error_count` for the composition root.
5. Every outbound datagram is admitted only when its first byte has the QUIC fixed bit `0x40` and its length is at most `MAX_DATAGRAM`.
6. The owner supplies monotonic `Duration` values externally; they are converted through the constructor's injected epoch `Instant` for quinn-proto.

Hardening constants:

| Constant | Value | Bound |
|---|---|---|
| `MAX_LIVE_CONNS_PER_PEER` | 2 | live half-open/established connection states per attributed peer; exactly the simultaneous-dial pair |
| `MAX_CONNECTION_STATES` | 64 | connection states endpoint-wide; caps worst-case receive buffering near 64 MiB |
| `STREAM_RECEIVE_WINDOW` | 64 KiB | per-stream receive buffering |
| `CONNECTION_RECEIVE_WINDOW` | 1 MiB | connection-wide receive buffering across all streams |

An inbound Initial over either cap is silently dropped: answering every Initial would be unbounded refusal amplification under a flood.

## Interface

```rust
use ed25519_dalek::{Signer as _, SigningKey};
use lattice_link_contract::{
    Chain, LinkError, LinkInput, LinkOutput, NodeId, PathKind, PeerLink, PeerState,
};
use lattice_reliable_contract::ReliableTransport;
use lattice_reliable_quic::{QuicIdentity, ReliableQuic};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct StubLink {
    node: NodeId,
}

impl PeerLink for StubLink {
    fn local_id(&self) -> NodeId { self.node }
    fn pin(&mut self, _: Duration, _: NodeId) -> Result<(), LinkError> { Ok(()) }
    fn unpin(&mut self, _: Duration, _: NodeId) {}
    fn is_pinned(&self, _: NodeId) -> bool { false }
    fn add_chains(&mut self, _: Duration, _: NodeId, _: &[Chain]) -> Result<(), LinkError> {
        Ok(())
    }
    fn remove_peer(&mut self, _: Duration, _: NodeId) {}
    fn send(&mut self, _: Duration, _: NodeId, _: &[u8]) {}
    fn path(&self, _: NodeId) -> Option<PathKind> { None }
    fn state(&self, _: NodeId) -> Option<PeerState> { None }
    fn rtt(&self, _: NodeId) -> Option<Duration> { None }
    fn handle(&mut self, _: Duration, _: LinkInput) {}
    fn poll_output(&mut self) -> Option<LinkOutput> { None }
    fn deadline(&self) -> Option<Duration> { None }
}

let key = SigningKey::from_bytes(&[5; 32]);
let node = NodeId::from_bytes(key.verifying_key().to_bytes());
let identity = QuicIdentity::new(node, Arc::new(move |msg| key.sign(msg).to_bytes()));
let mut transport = ReliableQuic::with_identity(StubLink { node }, identity, Instant::now())
    .expect("valid identity");
let handle = transport.handle();
assert_eq!(handle.local_id(), node);

// The composition root owns scheduling. In a real loop it waits for I/O or
// `transport.deadline()`, feeds the matching link input, and drives monotonic time.
transport.handle_link_input(Duration::ZERO, LinkInput::IoReady);
transport.drive(Duration::ZERO);
```

In production composition the signer closure is normally `Arc::new(move |msg| node_key.sign(msg))`, using `lattice-link-crypto::NodeKey::sign`; this crate intentionally does not depend on the Noise crypto implementation brick.

`ReliableQuic::poll_pairing` reports `PairingEvent::Accepted` (the link admitted an invite's deck) and `Connected`. When the link reports `Proved`, the transport closes its older connections to that peer, dials once more, and reports `Connected` for that new connection.

## Current limitations

- `PeerLink` pin membership is queryable via `PeerLink::is_pinned`: unpinning closes any active connection and stops re-dialing (RL-7, RL-26). Server-side pinning is also enforced by connectivity attribution, and QUIC performs mutual raw-key verification against that attribution.
- QUIC has no empty-stream announcement. `accept_bi` becomes ready when the peer's first stream frame arrives (data, finish, or reset), which is standard QUIC behavior.
- TLS 1.3 mutual authentication has an inherent client-side race: a dialing client can locally complete its handshake before the server's post-handshake attribution close arrives. Accept never yields a mismatched connection; a dial that wins that race fails immediately afterward instead of retroactively changing the already-returned `connect` result.
- `finish` and `reset` are synchronous contract operations implemented as best-effort bounded command submission. Handle-local double-ending is rejected, but a racing connection close can be reported after the synchronous operation has already returned `Ok`.
- Reads copy each pulled chunk through the command channel rather than sharing buffers; this preserves the no-shared-mutable-memory rule but is not zero-copy.
- Inbound handshakes are count-capped but not rate-limited: below the caps, endpoint CPU per Initial is still attacker-influenced, and the specification marks rate hardening as implementation scope outside the normative contract.
- `accept` is cancel-safe: a waiter dropped before the hand-off is skipped, and one dropped after it sends the connection back to the front of the accept queue. Only when the bounded command queue is full at that drop is the connection closed as refused instead of requeued.
- Path switching is invariant by construction because the link-facing virtual address never changes; the hybrid real-link integration tests prove an established connection and streams survive relay-to-direct switching.
