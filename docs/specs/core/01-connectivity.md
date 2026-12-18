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
- CX-29: Chains are deduplicated by endpoint elements at install; the terminal relay marker is part of those elements, so direct and relayed chains sharing one socket remain distinct.

## Interface upward

| Item | Contract |
|---|---|
| Address | `peer_id` only; never IP, port, or conn_id |
| `pin(peer_id)` / `unpin(peer_id)` | installs or removes the peer trust pin and closes any active control session on `unpin` |
| `add_chains(peer_id, chains)` | installs or replaces the peer's externally supplied chain set |
| remove peer | drops the peer's chains and runtime state without removing its pin |
| `send(peer_id, bytes)` | fire-and-forget, UDP semantics |
| receive | `(peer_id, bytes)` as discrete units, possibly reordered, duplicated, or lost |
| `path(peer_id)` | read-only `relayed \| direct`, derived from whether the selected chain traverses a relay; no control |
| `state(peer_id)` | read-only `connecting \| up \| stalled \| lost`; no control |
| `rtt(peer_id)` | read-only smoothed RTT of the selected chain (CX-21); no control |

- CX-6: One ping per `PING_INTERVAL` per chain per peer serves latency measurement, NAT keepalive, and hole-punch probe at once; no separate probe type exists.
- CX-7: A pong is sent on the same chain on which its ping arrived, and each chain's liveness is measured independently on its receive direction.
- CX-8: Selection picks the lowest smoothed RTT among the peer's up chains.
- CX-26: `send` has no error return — datagrams to a peer with no usable chain are dropped silently, and the state machine is how upper layers learn reachability.
- CX-47: Runtime-learned addr-exchange chains are connectivity-internal state layered over the externally supplied set rather than input to `add_chains`.
- CX-48: `state` and `path` return no value for a peer with no installed runtime state.
- CX-49: A `send` payload larger than `MAX_DATAGRAM` is silently dropped.
- CX-68: `rtt` returns no value while no chain is selected or the selected chain has no RTT sample.

## Connection state (per peer)
Connectivity owns connection quality, so it exposes state upward; presentation is owned by the ui layer.

- CX-9: Confirmed traffic is a valid authenticated control record received from the peer on any chain; upper-layer payload alone never confirms a chain because connectivity cannot validate upper-layer authentication.
- CX-10: State is read-only and informational; it never gates `send`, which accepts datagrams in every state.
- CX-57: Timeout-driven `lost` is sticky within an unchanged chain set and exits only on a fresh initiation trigger such as a chain becoming newly usable, chain installation, network change, outbound send, or inbound authenticated control.
- CX-58: An unproven direct chain is initiation-viable but not selection-usable until it is `up`; a configured relay chain remains initiation-viable even while discovery or reachability is unproven, because initiation attempts are how liveness is established.
- CX-69: An installed session whose last authenticated control record is at least `SESSION_STALE` old no longer blocks a fresh initiation.
  - With no confirmed record yet, the connecting clock is the staleness reference.
  - Initiation admission only: peer-state presentation still follows CX-61 and `LOST_TIMEOUT`.
- CX-59: Any authenticated control record received on a chain confirms that chain's receive-direction liveness, while only a matching pong confirms ping RTT.
- CX-60: `stalled` exits to `up` when matching pongs resume on the selected chain and its miss counter resets.
- CX-61: Absent stall or loss conditions, a peer remains `up` between `FRESH_WINDOW` and `LOST_TIMEOUT`.

| State | Entered when | Exits to |
|---|---|---|
| connecting | initial; no traffic confirmed yet | up (first confirmed traffic), lost (`LOST_TIMEOUT` unconfirmed or no initiation-viable chain) |
| up | traffic confirmed within `FRESH_WINDOW` | stalled (pong misses pass `STALL_THRESHOLD`), lost (`LOST_TIMEOUT` unconfirmed) |
| stalled | pongs on the selected chain missing beyond `STALL_THRESHOLD` while traffic flows and the chain is not dead | up (fresh confirmation), lost (`LOST_TIMEOUT` unconfirmed) |
| lost | no traffic confirmed for `LOST_TIMEOUT`, or no initiation-viable chain exists | connecting (any chain becomes initiation-viable — a condition, not an event) |

## Relay contract

Relay authentication, registration, discovery, forwarding, conn_id scoping, and observed-address behavior are owned by the child spec [01-connectivity-relay.md](01-connectivity-relay.md); the relay rule numbers CX-5, CX-11, CX-12, CX-13, CX-15, CX-16, CX-17, CX-27, CX-30, CX-50, and CX-62 live there.

## Control plane

Peer control metadata is end-to-end encrypted and authenticated between the two peers, and the relay is only a forwarding channel for these opaque bytes. Control-session cryptography, control records, the control wire format, and session bootstrap are owned by the child spec [01-connectivity-control.md](01-connectivity-control.md); the control-plane rule numbers CX-18, CX-19, CX-20, CX-25, CX-31 through CX-46, CX-51 through CX-56, and CX-63 through CX-67 live there.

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

## Constants

| Name | Meaning | Value |
|---|---|---|
| `MAX_DATAGRAM` | max connectivity payload bytes; must fit upper-layer handshake datagrams | code const |
| `RELAY_NONCE_BYTES` | exact relay challenge nonce length | 32 |
| `RELAY_SIGNATURE_BYTES` | exact ed25519 connect-proof signature length | 64 |
| `PING_INTERVAL`, `PONG_TIMEOUT`, `RELAY_KEEPALIVE` | ping cadence, direct-down timeout, relay refresh | code consts |
| `RTT_SAMPLES`, `RTT_MARGIN`, `SWITCH_HOLDDOWN`, `FRESH_WINDOW`, `STALL_THRESHOLD`, `LOST_TIMEOUT` | selection and peer-state tuning | code consts |
| `SESSION_STALE` | authenticated-record silence after which an installed session stops blocking initiation | code const |

## Invariants and open questions

- I-1: No upper-layer observable ever contains an IP, port, or conn_id; check: API surface type audit.
- I-2: No unauthenticated control byte changes peer, candidate, path, or connection state; check: spoofed-control harness test.
- I-3: A relay cannot read or forge ping, pong, addr-exchange, or metadata plaintext; check: malicious-relay harness test.
- TBD: unauthenticated discovery/forward still allows relay-level routing abuse and injection of opaque ciphertext — what is the mitigation path?
- TBD: what is the relay rate-limit policy? (out of scope for v1)
- TBD: how are forwards to dead conn_ids detected after a peer reconnect?
- TBD: how does a relay-less peer learn or refresh chains beyond pairing, addr-exchange, and configuration?
