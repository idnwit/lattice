# Connectivity control plane

Status: draft
Owns: the Noise-authenticated control plane of [01-connectivity.md](01-connectivity.md) — control-session cryptography, control records, control wire format, session bootstrap, and control-boundary payload admission and attribution.

Abstract: peer control metadata is end-to-end encrypted and authenticated between the two peers, and the relay is only a forwarding channel for these opaque bytes. This child of [01-connectivity.md](01-connectivity.md) owns the control-session rules; addressing, chain selection, and connection state stay in the parent.

## Noise control plane

- CX-31: The control session uses `Noise_IK_25519_ChaChaPoly_BLAKE2s`; the exact Noise library and wire version are implementation details owned by code.
- CX-32: The node identity key is the ed25519 signing key behind `peer_id`; the Noise static public key is the Montgomery birational image of that ed25519 public key, equivalent to libsodium `crypto_sign_ed25519_pk_to_curve25519`, and the Noise static secret is derived as the first 32 bytes of `SHA-512(seed)` with X25519 clamping applied at use time.
- CX-33: Upper-layer payload datagrams are forwarded only within a confirmed control session; payload before confirmation is dropped as ordinary loss, and the upper layer may retry it after the session confirms.
- CX-34: Control records inside the session include `CONFIRM`, `PING`, `PONG`, `ADDR_EXCHANGE`, and opaque extension `META`; their plaintext is never visible to a relay.
- CX-35: Every control record carries a monotonic counter used as its AEAD nonce, and the receiver drops repeated or too-old counters through a replay window.
- CX-36: Noise protects peer-to-peer control payloads, not relay-routing metadata: registration, relay routes, endpoints, timing, and packet sizes remain visible to the relay by design.
- CX-37: No peer, direct-path, candidate, or path-selection state changes on unauthenticated control bytes; relay route or source endpoint association is routing evidence only, never proof of control authenticity.
- CX-38: A replayed handshake or control record opens nothing, moves no path, and never resets a live session.
- CX-39: Both peers may initiate a control session concurrently; the session initiated by the bytewise lower `peer_id` wins and the other is discarded.
- CX-40: `UNKNOWN_INDEX` is rate-limited and never authoritative; it may trigger rehandshake but never removes a peer, session, candidate, or path by itself.
- CX-41: Installing a chain or sending to a peer without a live control session starts initiation, and initiation retries are bounded by a code-const budget.
- CX-42: A control session is allowed only with an installed pinned peer or a peer that proves the open pairing invite (PAIR-65), any other handshake drops without peer or session state, and unpinning closes any active control session for that peer.
- CX-79: Handshake limits are kept per source, and a flood of `INIT` from unknown sources never blocks an established session or its rehandshake.
- CX-43: The simple control profile still bounds handshake cost through exact frame shapes, per-source rate limits, bounded half-open sessions, bounded retries, and no peer state before authenticated confirmation.
- CX-44: A `peer_id` may be pinned or establish a control session only when its ed25519 public key is a canonical encoding, is not small-order, and belongs to the main subgroup; otherwise it is not a valid connectivity identity.
- CX-45: The X25519 implementation rejects non-contributory all-zero Diffie-Hellman results, and a handshake state is dropped after any handshake error rather than reused.
- CX-46: Syntactic text decoding of a `peer_id` does not by itself establish CX-44 validity.
- CX-51: A confirmed control session is cryptographically established when the Noise handshake completes; both peers send `CONFIRM` as their first control record.
- CX-52: Upper-layer payload bytes passed to connectivity must already have the fixed payload bit set in their first byte, and connectivity silently drops outbound payload bytes without it.
- CX-53: The initiator carries a per-peer nonzero `session_index: u32` and, while pairing, the invite secret and its own name in the Noise hello payload; the responder adopts the index for that session, and `UNKNOWN_INDEX` echoes the unrecognized index.
- CX-54: A rehandshake for one peer allocates a session index different from that peer's immediately preceding index whenever the u32 space permits.
- CX-55: Ping timestamps encode the sender's monotonic time as saturating nanoseconds in u64 and are opaque to the echoing peer.
- CX-56: An inbound `INIT` is dropped without creating session state unless its authenticated identity satisfies CX-44 and the peer is allowed by CX-42; once authenticated, the arrival route is routing evidence even when it matches no previously installed chain.
- CX-67: A relayed upper-layer payload datagram is delivered to the upper layer only when exactly one pinned confirmed peer has an authenticated control session on that relay route; otherwise it drops as ordinary loss.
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
| `ADDR_EXCHANGE` | sender's chains in the binary chain-list format below |
| `META` | bounded extension metadata owned by this spec or a later version |

- CX-18: The first byte classifies only connectivity control frames and upper-layer packets, and no unauthenticated connectivity plaintext control message exists.
- CX-19: Ping, pong, and addr-exchange affect state only after successful Noise authentication and replay checks; the relay route or source endpoint chooses the chain being measured but never authenticates the record.
- CX-20: The ping timestamp comes from a monotonic clock, is echoed verbatim in the pong, and is never wall clock.

### `ADDR_EXCHANGE` chain-list payload

The payload is binary and is not the textual `peer_id@chain` form.

| Position | Content |
|---|---|
| byte 0 | unsigned entry count `n`, with `0 ≤ n ≤ MAX_ADDR_CHAINS` |
| bytes 1 onward | exactly `n` concatenated chain entries, in order |
| end | immediately after the final declared entry |

| Tag | Chain | Address bytes | Port bytes | Total entry bytes |
|---|---|---:|---:|---:|
| `0x00` | direct IPv4 | 4 | 2 | 7 |
| `0x01` | relayed IPv4 | 4 | 2 | 7 |
| `0x02` | direct IPv6 | 16 | 2 | 19 |
| `0x03` | relayed IPv6 | 16 | 2 | 19 |

- CX-63: Each chain entry is exactly one tag byte, then the network-order address bytes shown for its tag, then one unsigned big-endian 16-bit port.
- CX-64: Tags `0x00` through `0x03` are the complete tag set, and any other tag rejects the whole record.
- CX-65: A missing count, a count above `MAX_ADDR_CHAINS`, a truncated entry, missing entries, or trailing bytes rejects the whole record without partial application.
- CX-66: A count of zero encodes an empty advertisement, and an encoder never emits more than `MAX_ADDR_CHAINS` entries.

## Session bootstrap

```mermaid
sequenceDiagram
    B->>Relay: register
    A->>Relay: Noise INIT, naming B
    Relay->>B: Noise INIT with the address of A
    B->>A: Noise RESP back through the relay
    A->>B: encrypted CONFIRM
    B->>A: encrypted CONFIRM
    par relay-first data
        A->>B: upper-layer payload over relay
    and background direct upgrade
        A->>B: encrypted addr-exchange, both ways (answered on the same route, CX-25)
        A->>B: encrypted ping direct — ping IS the punch
        B->>A: encrypted pong — direct chain up
    end
    A->>B: upper-layer payload over direct chain
```

- CX-25: A responder answers on the relay route or endpoint where the datagram arrived, and never starts a session over a relay route it only learned that way.

## Constants

| Name | Meaning | Value |
|---|---|---|
| `CONTROL_REPLAY_WINDOW` | accepted control-record counter window | code const |
| `MAX_CONTROL_DATAGRAM` | largest outer connectivity control datagram | code const |
| `MAX_ADDR_CHAINS` | largest chain count in one addr-exchange record | 16 |
