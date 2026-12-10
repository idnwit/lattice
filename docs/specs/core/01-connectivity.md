# Connectivity

Status: draft
Owns: peer identity (keypair, `peer_id`), unified peer addressing (`peer_id@chain`), the datagram service between peers — relay forwarding, authenticated control metadata, NAT hole-punching, ping measurement, path selection — and per-peer connection state.

Abstract: Connectivity is a UDP-style datagram service: unreliable, unordered, lossy, size-bounded. Peer control metadata is end-to-end authenticated and encrypted with Noise so relay operators can forward it without reading or forging it. Connectivity depends only on UDP sockets and, optionally, a relay.

```mermaid
flowchart TB
    upper["upper layers: send(peer_id, bytes)"] --- conn["CONNECTIVITY — authenticated control plane + candidate chains per peer"] --- udp["UDP sockets · relay (optional)"]
```

## Addressing
Every peer address has one unified form `peer_id@<chain>`, direct and relayed alike; a chain is slash-separated elements, and v1 allows no dns, no tcp, and no other transports.

| Chain form | Meaning |
|---|---|
| `peer_id@/ip4/<ip>/udp/<port>` (`ip6` likewise) | direct: the machine's own UDP endpoint |
| `peer_id@/ip4/<ip>/udp/<port>/relay` | relayed: a relay forwarding to the peer; `relay` is the terminal marker |

- CX-1: Relayed is not a different kind of address but a chain that happens to traverse a relay; conn_id is relay-internal machinery and never appears in an external address.
- CX-2: A peer may carry multiple chains — LAN, public, relay — and every chain is a path candidate.
- CX-3: The layer learns a peer's chains from pair-time contact info, addr-exchange during hole punching, and configuration.
- CX-4: A relay is optional — a peer with a usable direct chain is reachable without one — and a peer is unreachable only when no usable chain exists.
- CX-28: A direct chain is usable when `up`; a relay chain is usable when the relay connection is live and discovery yields a conn_id for the peer.
- CX-29: Chains are deduplicated by endpoint elements at install.

## Interface upward

| Item | Contract |
|---|---|
| Address | `peer_id` only; never IP, port, or conn_id |
| `add_chains(peer_id, chains)` | installs or replaces the peer's chain set; pairing, configuration, and addr-exchange feed chains in through it |
| remove peer | drops the peer's chains and all state |
| `send(peer_id, bytes)` | fire-and-forget, UDP semantics |
| receive | `(peer_id, bytes)` as discrete units, possibly reordered, duplicated, or lost |
| `path(peer_id)` | read-only `relayed \| direct`, derived from whether the selected chain traverses a relay; no control |
| `state(peer_id)` | read-only `connecting \| up \| stalled \| lost`; no control |

- CX-5: The relay verifies `peer_id` ownership at `connect`, and only there; `discovery` and `forward` are unauthenticated relay-routing operations.
- CX-6: One ping per `PING_INTERVAL` per chain per peer serves latency measurement, NAT keepalive, and hole-punch probe at once; no separate probe type exists.
- CX-7: A pong is sent on the same chain on which its ping arrived, and each chain's liveness is measured independently on its receive direction.
- CX-8: Selection picks the lowest smoothed RTT among the peer's up chains.
- CX-26: `send` has no error return — datagrams to a peer with no usable chain are dropped silently, and the state machine is how upper layers learn reachability.

## Connection state (per peer)
Connectivity owns connection quality, so it exposes state upward; presentation is owned by the ui layer.

- CX-9: Confirmed traffic is a valid authenticated control record received from the peer on any chain; upper-layer payload alone never confirms a chain because connectivity cannot validate upper-layer authentication.
- CX-10: State is read-only and informational; it never gates `send`, which accepts datagrams in every state.

| State | Entered when | Exits to |
|---|---|---|
| connecting | initial; no traffic confirmed yet | up (first confirmed traffic), lost (`LOST_TIMEOUT` unconfirmed or no usable chain) |
| up | traffic confirmed within `FRESH_WINDOW` | stalled (pong misses pass `STALL_THRESHOLD`), lost (`LOST_TIMEOUT` unconfirmed) |
| stalled | pongs on the selected chain missing beyond `STALL_THRESHOLD` while traffic flows and the chain is not dead | up (fresh confirmation), lost (`LOST_TIMEOUT` unconfirmed) |
| lost | no traffic confirmed for `LOST_TIMEOUT`, or no usable chain exists | connecting (any chain becomes usable — a condition, not an event) |

## Peer identity and relay contract

| Message | Content | Reply |
|---|---|---|
| connect | `peer_id` + fresh random nonce + signature over it | `conn_id: u32` + sender's observed external address |
| discovery | target `peer_id` | target's `conn_id` or not-found |
| forward | request: dest `conn_id: u32` + bytes; delivery: src `conn_id: u32` + bytes | — |

- CX-11: `peer_id` is a one-to-one encoding of the public key; `encode` and its inverse exist, and the concrete format is a code const.
- CX-12: The connect request carries the nonce and its signature together, so verification needs no extra round trip; the relay derives the public key from the sent `peer_id`, verifies the signature, and rejects the connection on failure.
- CX-13: Forward-request carries the destination conn_id, delivery toward the receiver carries the source conn_id alongside the payload, and the receiver maps conn_id→peer_id using its own discovery results.
- CX-15: The relay copies payload bytes verbatim and never inspects them.
- CX-16: A conn_id is relay-assigned, unique per live registration, and invalidated when that registration disconnects; after the node's own relay reconnect all discoveries are re-run.
- CX-17: While using a relay, the node refreshes the registration every `RELAY_KEEPALIVE` with a lightweight refresh that keeps conn_id stable, independent of per-peer pings.
- CX-27: A conn_id is meaningful only within the one relay connection it was issued or learned on; discovery results and forwarded-datagram peer attribution are scoped by that relay connection, never globally.
- CX-30: The node adopts the observed external address from its connect reply as a direct-chain candidate for itself and carries it in addr-exchange payloads.

## Noise control plane

Peer control metadata is end-to-end encrypted and authenticated between the two peers. The relay is only a forwarding channel for these opaque bytes.

- CX-31: The control session uses `Noise_IK_25519_ChaChaPoly_BLAKE2s`; the exact Noise library and wire version are implementation details owned by code.
- CX-32: The node identity key is the signing key behind `peer_id`; each node also has a canonical X25519 image of that key for Noise, whose exact conversion is a code const, and the receiver rejects a handshake unless the Noise static key is the canonical image of the claimed `peer_id`.
- CX-33: Upper-layer payload datagrams are forwarded only within a confirmed control session; payload before confirmation is dropped as ordinary loss, and the upper layer may retry it after the session confirms.
- CX-34: Control records inside the session include `CONFIRM`, `PING`, `PONG`, `ADDR_EXCHANGE`, and opaque extension `META`; their plaintext is never visible to a relay.
- CX-35: Every control record carries a monotonic counter used as its AEAD nonce, and the receiver drops repeated or too-old counters through a replay window.
- CX-36: Noise protects peer-to-peer control payloads, not relay-routing metadata: connect, discovery, conn_id liveness, endpoints, timing, and packet sizes remain visible to the relay by design.
- CX-37: No peer, direct-path, candidate, or path-selection state changes on unauthenticated control bytes; relay conn_id or source endpoint association is routing evidence only, never proof of control authenticity.
- CX-38: A replayed handshake or control record opens nothing, moves no path, and never resets a live session.
- CX-39: Both peers may initiate a control session concurrently; the session initiated by the bytewise lower `peer_id` wins and the other is discarded.
- CX-40: `UNKNOWN_INDEX` is rate-limited and never authoritative; it may trigger rehandshake but never removes a peer, session, candidate, or path by itself.
- CX-41: Installing a chain or sending to a peer without a live control session starts initiation, and initiation retries are bounded by a code-const budget.
- TBD: whether cookie-based return-routability and trusted-peer tags enter the v1 wire or remain later anti-DoS hardening.

## Wire format

Connectivity datagrams are classified without inspecting upper-layer plaintext. Upper-layer payload datagrams always have the fixed payload bit set in their first byte, control frames use type bytes outside that space, and the exact bit position is a wire code const.

| Outer type | Meaning |
|---|---|
| Noise `INIT` | control-session initiation |
| Noise `RESP` | control-session response |
| Noise `DATA` | encrypted control record |
| Noise `UNKNOWN_INDEX` | peer has no matching control session |
| upper-layer packet | opaque upper-layer payload |

| Control record | Plaintext content |
|---|---|
| `CONFIRM` | confirms a newly established session |
| `PING` | seq `u64` + monotonic send timestamp |
| `PONG` | echoed seq + timestamp |
| `ADDR_EXCHANGE` | sender's chains in the unified chain format |
| `META` | bounded extension metadata owned by this spec or a later version |

- CX-18: The first byte classifies only connectivity control frames and upper-layer packets, and no unauthenticated connectivity plaintext control message exists.
- CX-19: Ping, pong, and addr-exchange affect state only after successful Noise authentication and replay checks; relay conn_id or source endpoint chooses the chain being measured but never authenticates the record.
- CX-20: The ping timestamp comes from a monotonic clock, is echoed verbatim in the pong, and is never wall clock.

## Ping, punching, and selection

- CX-21: Smoothed RTT is the minimum of the last `RTT_SAMPLES` samples; a switch requires both an `RTT_MARGIN` improvement and `SWITCH_HOLDDOWN` elapsed.
- CX-22: Hole-punching applies only when both peers share a relay chain for signaling; otherwise the layer sends to the direct endpoint — working on LAN and open internet — and failure is silent per UDP semantics, with nothing more attempted.
- CX-23: A direct chain goes down after `PONG_TIMEOUT` without authenticated pongs, and traffic falls back to a relay chain when one exists.
- CX-24: Addr-exchange is retransmitted on the ping cadence until a direct chain first comes up, re-sent when the sender's chains change or a previously-up direct chain dies, and applied on receipt with re-punch only if an endpoint actually changed.

| State | Entered when | Exits to |
|---|---|---|
| down | initial state of a direct chain; `PONG_TIMEOUT` without authenticated pong | punching (authenticated addr-exchange), up (authenticated pong revives) |
| punching | authenticated addr-exchange received, no direct pong yet | up (first authenticated pong), down (`PONG_TIMEOUT`) |
| up | first authenticated pong received on direct chain | down (`PONG_TIMEOUT`) |

## Session bootstrap

```mermaid
sequenceDiagram
    A->>Relay: connect
    B->>Relay: connect
    Note over A,B: reply: conn_id + observed addr, then discovery(B) → conn_id_B
    A->>B: Noise INIT through relay forward
    B->>A: Noise RESP through relay forward
    A->>B: encrypted CONFIRM
    A->>B: encrypted addr-exchange, both ways (answered to source conn_id, CX-25)
    A->>B: encrypted ping direct — ping IS the punch
    B->>A: encrypted pong — direct chain up
    A->>B: upper-layer payload over selected chain
```

- CX-25: The responder answers addr-exchange directly to the source conn_id; it needs no discovery of its own.

## Constants

| Name | Meaning | Value |
|---|---|---|
| `MAX_DATAGRAM` | max connectivity payload bytes; must fit upper-layer handshake datagrams | code const |
| `CONTROL_REPLAY_WINDOW` | accepted control-record counter window | code const |
| `PING_INTERVAL`, `PONG_TIMEOUT`, `RELAY_KEEPALIVE` | ping cadence, direct-down timeout, relay refresh | code consts |
| `RTT_SAMPLES`, `RTT_MARGIN`, `SWITCH_HOLDDOWN`, `FRESH_WINDOW`, `STALL_THRESHOLD`, `LOST_TIMEOUT` | selection and peer-state tuning | code consts |

## Invariants and open questions

- I-1: No upper-layer observable ever contains an IP, port, or conn_id. Check: API surface type audit.
- I-2: No unauthenticated control byte changes peer, candidate, path, or connection state. Check: spoofed-control harness test.
- I-3: A relay cannot read or forge ping, pong, addr-exchange, or metadata plaintext. Check: malicious-relay harness test.
- TBD: unauthenticated discovery/forward still allows relay-level routing abuse and injection of opaque ciphertext — what is the mitigation path?
- TBD: what is the relay rate-limit policy? (out of scope for v1)
- TBD: how are forwards to dead conn_ids detected after a peer reconnect?
- TBD: how does a relay-less peer learn or refresh chains beyond pairing, addr-exchange, and configuration?
