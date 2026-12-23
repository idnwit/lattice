# Connectivity relay contract

Status: draft
Owns: the relay protocol for [01-connectivity.md](01-connectivity.md): worker registration, forwarding, bounds, and the return after a long silence.

Abstract: the relay is an untrusted UDP forwarder. A worker registers so that the relay knows its address. A client, such as a deck, never registers: it sends to the relay port and names the worker. The relay may lose any datagram and never repairs or reports a loss, because the layers above recover by themselves.

```mermaid
sequenceDiagram
    participant C as client (deck)
    participant R as relay
    participant W as worker
    W->>R: register (signed)
    R-->>W: challenge
    Note over W,R: repeated every RELAY_KEEPALIVE
    C->>R: by-worker: worker tag + payload
    R->>W: by-client: client address + payload
    W->>R: by-client: client address + reply
    R->>C: by-worker: worker tag + reply
```

## Messages

The first byte is the message type, and the payload is the rest of the datagram.

| Message | Between | Fields after the type | Bytes |
|---|---|---|---|
| `register` | worker → relay | `peer_id` 32, nonce 32, signature 64 | 129 |
| `challenge` | relay → worker | nonce 32, observed address of the worker | 40 or 52 |
| `by-worker` | client ↔ relay | worker tag 16, payload | 17 + payload |
| `by-client` | relay ↔ worker | client address, payload | 8 or 20 + payload |

- CX-11: `peer_id` is a one-to-one encoding of the public key: binary form is the 32 public-key bytes, and canonical text form is exactly 64 lowercase hexadecimal characters; decoders reject wrong lengths, non-hex characters, and uppercase hex.
- CX-70: The worker tag is the first 16 bytes of the worker's `peer_id`, so a full datagram still fits a 1280-byte IPv6 link.
- CX-71: An address is one family byte, the IP bytes, and a two-byte port, which makes 7 bytes for IPv4 and 19 for IPv6.

## Registration

- CX-12: The signature is an ed25519 signature by the sent `peer_id` over the domain-separated bytes `lattice/1 relay-connect` followed by the nonce.
- CX-50: A nonce is valid only for the source address that received it and only for a short time, and the relay stores nothing for it.
- CX-5: The relay answers every well-formed `register` with a `challenge` that carries its current nonce, and installs or renews the registration only when the sent nonce and signature are valid.
- CX-17: A worker sends `register` every `RELAY_KEEPALIVE`, at once when a `challenge` brings a nonce it has not signed yet, and every `RELAY_REGISTER_RETRY` while its last `register` has no answer.
- CX-62: A worker with a configured relay keeps registering for as long as it runs, so it returns by itself after a relay restart or an address change.

## Forwarding

- CX-72: A relayed chain names its relay completely, so a client reaches a worker through any relay without a relay setting or registration of its own.
- CX-13: The relay delivers a `by-worker` datagram from a client to the registered worker with that tag, as `by-client` with the client's address.
- CX-73: The relay delivers a `by-client` datagram from a registered worker to that client address, as `by-worker`, only when that client sent to that worker within `RELAY_FLOW_TTL`.
- CX-15: The relay copies payload bytes verbatim and never inspects them.
- CX-74: The relay drops every other datagram silently.
- CX-75: The worker tag and the client address are only routing hints, and the peers authenticate each other end to end (CX-37).

## Bounds

- CX-76: The number of remembered clients is bounded per worker, and at the bound the client that was silent longest gives way.
- CX-77: The number of registrations is bounded in total and per source IP, and a new worker never displaces a live one.

## Peer rules

- CX-30: A worker adopts the address in a `challenge` as its own direct candidate, and adopts the client address of an authenticated record as a direct candidate of that peer.
- CX-78: The relay route of a session follows its newest authenticated record, so a peer whose address changed keeps its session.

## Return after a long silence

A computer that slept, lost its network, or was switched off for hours finds every timer on the other side expired. Nothing needs a repair step, because each layer returns by its normal cadence.

| Layer | State after a long silence | What brings it back |
|---|---|---|
| registration | expired at the relay | the next `register` gets a fresh `challenge`, and the worker answers it at once (CX-17) |
| relay route | the relay forgot the client | there is nothing to open: the next datagram of the client is remembered and delivered (CX-13) |
| control session | possibly forgotten or on an old address | pings move the route (CX-78), and a session without answers is initiated again after `SESSION_STALE` (CX-69) |
| reliable connection | closed on one side only | the side that forgot it answers with a reset, the dialer dials again (RL-15), and the new connection replaces the old one (RL-28) |
| synced state | behind | journal replay or a snapshot (SM-14) |

- CX-80: A return never depends on detecting a wake, an address change, or a relay restart, and such a signal only makes it faster.
- CX-81: A client keeps trying for as long as it runs, however long its worker is away.
- CX-82: Once both peers run and reach the relay, they are connected again within `RETURN_BOUND`, however long the silence was.

## Invariants

- I-RL-1: The relay decides everything from the received datagram and the given time, so every case above runs in a simulator without a socket or a real clock; check: simulated-network tests.
- I-RL-2: After any order of sleep, address change, and restart of client, worker, and relay, CX-82 holds; check: property test over random schedules with loss.
- I-RL-3: No datagram makes the relay fail or send a reply larger than the datagram it answers; check: fuzz and property test.
