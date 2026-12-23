# `lattice-relay-proto`

Shared sans-IO relay protocol primitive for the network domain: the lossy forwarder of [01-connectivity-relay.md](../../../docs/specs/core/01-connectivity-relay.md).

## Contents

| Module | Contents |
|---|---|
| `types` | peer byte identity, worker tag, verifier, MAC and signer boundaries, budgets, transmit actions |
| `wire` | `RelayFrame<P>` codec for the four datagrams |
| `server` | `RelayServerEngine<P, V, M>`: registrations, forwarding, bounds, expiry, status snapshot |
| `registration` | `RelayRegistration<P, S>`: the worker side that keeps one registration alive |

A client has no engine: it sends `by-worker` and reads `by-worker`, with no state at the relay it must open.

## Wire

The first byte is the type. The values avoid connectivity control tags `0x00`–`0x03` and the payload bit `0x40`.

| Type | Message | Bytes after the type |
|---|---|---|
| `0x30` | `register` | `peer_id` 32, nonce 32, signature 64 |
| `0x31` | `challenge` | nonce 32, address |
| `0x32` | `by-worker` | worker tag 16, payload |
| `0x33` | `by-client` | address, payload |

An address is a family byte (4 or 6), the IP bytes, and a big-endian port.

## Interface

```rust
use lattice_relay_proto::{
    RelayFrame, RelayRegistration, RelayServerConfig, RelayServerEngine, VerifyDecision,
};
use std::net::SocketAddr;
use std::time::Duration;

let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
let worker: SocketAddr = "127.0.0.1:7401".parse().unwrap();

// Test-only mocks: the "signature" repeats the nonce and the "MAC" folds its input.
// Production composes ed25519 and a keyed MAC with a random boot secret.
let signer = |nonce: &[u8; 32]| {
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(nonce);
    signature
};
let verifier = |_peer: &[u8; 32], nonce: &[u8; 32], signature: &[u8; 64]| {
    if signature[..32] == nonce[..] { VerifyDecision::Accept } else { VerifyDecision::Reject }
};
let mac = |data: &[u8]| {
    let mut out = [0u8; 32];
    for (index, byte) in data.iter().enumerate() {
        out[index % 32] ^= byte.wrapping_add(1);
    }
    out
};

let mut registration = RelayRegistration::new([1u8; 32], relay, signer);
let mut server = RelayServerEngine::new(RelayServerConfig::default(), verifier, mac);

// The first register gets a challenge, which is signed and sent back at once.
let mut next = registration.tick(Duration::ZERO);
while let Some(register) = next {
    let frame = RelayFrame::<[u8; 32]>::decode(register.bytes()).unwrap();
    let out = server.handle_at(worker, frame, Duration::ZERO);
    let challenge = out.transmit().unwrap();
    let frame = RelayFrame::<[u8; 32]>::decode(challenge.bytes()).unwrap();
    next = registration.handle(relay, &frame, Duration::ZERO);
}
assert_eq!(server.registration_count(), 1);
assert_eq!(registration.observed(), Some(worker));
```

## Rules

- Time is an input, a datagram out is a result, and no engine owns a socket, clock, key, or randomness.
- A nonce is `MAC(epoch, source address)`, the relay stores nothing for it, and only the current and previous epoch are accepted (CX-50). An epoch is half of `challenge_ttl`.
- Every well-formed `register` is answered with a `challenge`; only a valid nonce and signature install or renew (CX-5).
- Registrations are keyed by `peer_id` with a tag index and an address index. A live tag or a full bound refuses a new worker and never displaces a live one (CX-77). A registration from the address of another worker replaces it, because the nonce proves who holds the address.
- `by-worker` remembers the client and forwards it; only these datagrams extend `flow_ttl` (CX-73). At `max_clients` the client silent longest gives way (CX-76).
- `by-client` is forwarded only from a registered address to a remembered client.
- A `by-worker` from the worker's own address is dropped, so no reply to a source grows (I-RL-3).
- Lifetimes sit in one time-ordered queue, so a datagram never scans all entries.

## Not responsible

No socket, task, thread, or clock; no ed25519 or MAC implementation; no payload authentication, path selection, or reliability. A lost datagram is UDP loss.

## Limits

A peer that was never answered looks the same to the worker as one refused at a bound, because the protocol has no refusal message. The relay logs refusals (RB-8).
