# Connectivity

Status: draft
Owns: peer identity (keypair, `peer_id`), unified peer addressing (`peer_id@chain`), the datagram service between peers — relay forwarding, NAT hole-punching, ping measurement, path selection — and per-peer connection state.

Abstract: Connectivity is a UDP-style datagram service: unreliable, unordered, lossy, size-bounded. Upper layers build ordered, reliable abstractions on top. It depends only on UDP sockets and, optionally, a relay.

```mermaid
flowchart TB
    upper["upper layers: send(peer_id, bytes)"] --- conn["CONNECTIVITY — candidate chains per peer: picks fastest, invisible upward"] --- udp["UDP sockets · relay (optional)"]
```

## Addressing
Every peer address has one unified form `peer_id@<chain>`, direct and relayed alike; a chain is slash-separated elements, and v1 allows no dns, no tcp, and no other transports.

| Chain form | Meaning |
|---|---|
| `peer_id@/ip4/<ip>/udp/<port>` (`ip6` likewise) | direct: the machine's own UDP endpoint |
| `peer_id@/ip4/<ip>/udp/<port>/relay` | relayed: the endpoint is a relay forwarding to the peer; `relay` is the terminal marker |

- CX-1: Relayed is not a different kind of address but a chain that happens to traverse a relay; conn_id is relay-internal machinery and never appears in an external address.
- CX-2: A peer may carry multiple chains — LAN, public, relay — and every chain is a path candidate.
- CX-3: The layer learns a peer's chains from pair-time contact info, addr-exchange during hole punching, and configuration.
- CX-4: A relay is optional — a peer with a usable direct chain is reachable without one — and a peer is unreachable only when no usable chain exists, unreachable being the only error condition.

## Interface upward
| Item | Contract |
|---|---|
| Address | `peer_id` only; never IP, port, or conn_id |
| `send(peer_id, bytes)` | fire-and-forget, UDP semantics |
| receive | `(peer_id, bytes)` unordered, duplicated, or lost |
| `path(peer_id)` | read-only `relayed \| direct`, derived from whether the selected chain traverses a relay; no control |
| `state(peer_id)` | read-only `connecting \| up \| stalled \| lost`; no control |

- CX-5: The relay verifies `peer_id` ownership at `connect`, and only there; `discovery` and `forward` are unauthenticated (decision: spoofing risk accepted for v1).
- CX-6: One ping per `PING_INTERVAL` per chain per peer serves latency measurement, NAT keepalive, and hole-punch probe at once; no separate probe type exists.
- CX-7: A pong is sent on the same chain on which its ping arrived, and each chain's liveness is measured independently on its receive direction.
- CX-8: Selection picks the lowest smoothed RTT among the peer's up chains.

## Connection state (per peer)
Connectivity owns connection quality, so it exposes state upward; presentation is owned by [../ui/01-pairing-connectivity.md](../ui/01-pairing-connectivity.md).

- CX-9: Confirmed traffic is any valid data or pong datagram received from the peer on any chain.
- CX-10: State is read-only and informational; it never gates `send`, which accepts datagrams in every state.

| State | Entered when | Exits to |
|---|---|---|
| connecting | initial; no traffic confirmed yet | up (first confirmed traffic), lost (`LOST_TIMEOUT` unconfirmed or no usable chain) |
| up | traffic confirmed within `FRESH_WINDOW` | stalled (pong misses pass `STALL_THRESHOLD`), lost (`LOST_TIMEOUT` unconfirmed) |
| stalled | pongs missing beyond `STALL_THRESHOLD` while traffic flows and the chain is not dead | up (fresh confirmation), lost (`LOST_TIMEOUT` unconfirmed) |
| lost | no traffic confirmed for `LOST_TIMEOUT`, or no usable chain exists | connecting (a usable chain appears) |

## Peer identity and relay contract
| Message | Content | Reply |
|---|---|---|
| connect | `peer_id` + signature | `conn_id: u32` + sender's observed external address |
| discovery | target `peer_id` | target's `conn_id` or not-found |
| forward | request: dest `conn_id: u32` + bytes; delivery: src `conn_id: u32` + bytes | — |

- CX-11: `peer_id` is a one-to-one encoding of the public key; `encode` and its inverse exist, and the concrete format is a code const.
- CX-12: At `connect` the peer signs a connect-time challenge with its private key; the relay derives the public key from the sent `peer_id`, verifies the signature, and rejects the connection on failure.
- CX-13: Forward-request carries the destination conn_id; delivery toward the receiver carries the source conn_id alongside the payload.
- CX-14: The receiver maps conn_id→peer_id using its own discovery results.
- CX-15: The relay copies payload bytes verbatim and never inspects them.
- CX-16: A conn_id is relay-assigned, unique per live registration, and invalidated when that registration disconnects; after the node's own relay reconnect all discoveries are re-run.
- CX-17: While using a relay, the node keeps the registration alive with a refresh every `RELAY_KEEPALIVE`, independent of per-peer pings.
- TBD: exact challenge construction?

## Wire format
| Tag | Type | Body |
|---|---|---|
| 0 | data | opaque upper-layer bytes |
| 1 | ping | seq `u64` + send timestamp |
| 2 | pong | echoed seq + timestamp |
| 3 | addr-exchange | sender's chains in the unified chain format |

- CX-18: The first payload byte is a connectivity-internal type tag on both relayed and direct chains, stripped before delivery upward and not counted against `MAX_DATAGRAM`; unknown tags are dropped.
- CX-19: Ping, pong, and addr-exchange are accepted only from sources already associated with the peer: its relay conn_id or an endpoint of its announced chains.
- CX-20: The ping timestamp comes from a monotonic clock, is echoed verbatim in the pong, and is never wall clock.

## Ping, punching, and selection
- CX-21: Smoothed RTT is the minimum of the last `RTT_SAMPLES` samples; a switch requires both an `RTT_MARGIN` improvement and `SWITCH_HOLDDOWN` elapsed.
- CX-22: Hole-punching applies only when both peers share a relay chain for signaling; otherwise the layer sends to the direct endpoint — working on LAN and open internet — and failure is silent per UDP semantics, with nothing more attempted.
- CX-23: A direct chain goes down after `PONG_TIMEOUT` without pongs, and traffic falls back to a relay chain when one exists.
- CX-24: Addr-exchange is retransmitted on the ping cadence until a direct chain first comes up, re-sent when the sender's chains change or a previously-up direct chain dies, and applied on receipt with re-punch only if an endpoint actually changed.

| State | Entered when | Exits to |
|---|---|---|
| down | initial state of a direct chain; `PONG_TIMEOUT` without pong | punching (addr-exchange), up (any pong revives) |
| punching | addr-exchange received, no direct pong yet | up (first pong), down (`PONG_TIMEOUT`) |
| up | first pong received on direct chain | down (`PONG_TIMEOUT`) |

## Session bootstrap
```mermaid
sequenceDiagram
    A->>Relay: connect
    B->>Relay: connect
    Note over A,B: reply: conn_id + observed addr#59; then discovery(B) → conn_id_B
    A->>B: addr-ex fwd, both ways (answered to source conn_id, CX-25)
    A->>B: ping direct — ping IS the punch
    B->>A: pong — direct chain up
```

- CX-25: The responder answers addr-exchange directly to the source conn_id; it needs no discovery of its own.

## Constants
| Name | Meaning | Value |
|---|---|---|
| `MAX_DATAGRAM` | max upper payload bytes per datagram; fits upper-layer handshake datagrams | code const |
| `PING_INTERVAL`, `PONG_TIMEOUT`, `RELAY_KEEPALIVE` | ping cadence, direct-down timeout, relay refresh | code consts |
| `RTT_SAMPLES`, `RTT_MARGIN`, `SWITCH_HOLDDOWN`, `FRESH_WINDOW`, `STALL_THRESHOLD`, `LOST_TIMEOUT` | selection and peer-state tuning | code consts |

## Invariants and open questions
- I-1: No upper-layer observable ever contains an IP, port, or conn_id. Check: API surface type audit.
- TBD: unauthenticated discovery/forward allows spoofing and injection — accepted for v1, what is the mitigation path?
- TBD: what is the relay rate-limit policy? (out of scope for v1)
- TBD: how are forwards to dead conn_ids detected after a peer reconnect?
- TBD: how does a relay-less peer learn or refresh chains beyond pairing, addr-exchange, and configuration?
