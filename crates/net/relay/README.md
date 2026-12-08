# `lattice-relay`

Shared sans-IO relay protocol primitive for the network domain.

## Contents

| Module | Contents |
|---|---|
| `types` | `RelayPeerId` byte-identity capability, `RelayTransmit` outbound datagram action |
| `wire` | `RelayFrame<P>`, `RelayWireError`, minimal `REGISTER`/`SEND`/`RECV` datagram codec |
| `client` | `RelayClientEngine<P>`: registration state and payload wrapping for one relay endpoint |
| `server` | `RelayServerEngine<P>`: registration table and forwarding decisions |

## Interface

The peer identity is generic. Any type with a canonical byte encoding can be used when it implements `AsRef<[u8]>`, `TryFrom<&[u8]>`, `Clone`, `Ord`, and `'static`; the blanket `RelayPeerId` implementation covers those types. This example uses `[u8; 32]`, which already satisfies the capability:

```rust
use bytes::Bytes;
use lattice_relay::{RelayClientEngine, RelayFrame, RelayServerEngine};
use std::net::SocketAddr;

let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
let peer: [u8; 32] = [1; 32];

// Client side: register once, then wrap peer payloads.
let mut client = RelayClientEngine::new(peer, relay);
let register = client.start().expect("first start emits registration");
// Send `register.bytes()` to `register.to()` over the caller's transport.
let action = client.send_to_peer([2; 32], Bytes::from_static(b"hi"));

// Server side: feed decoded frames, perform the returned actions.
let mut server = RelayServerEngine::<[u8; 32]>::new();
let frame = RelayFrame::<[u8; 32]>::decode(register.bytes()).expect("valid frame");
let actions = server.handle(register.to(), frame);
for action in actions {
    // Send `action.bytes()` to `action.to()` over the caller's transport.
}
```

This crate is independent: it does not depend on `lattice-link-contract` or any other lattice crate. Composition layers choose the concrete peer type. Lattice currently uses link-contract `NodeId`, which implements the required byte conversions.

## Responsibilities

- Defines the temporary relay wire profile.
- Keeps client and server protocol logic sans-IO.
- Produces `RelayTransmit` actions for a caller-owned datagram transport.

## Not responsible

- No UDP socket, task, runtime, timer, or clock ownership.
- No peer authentication, Noise, encryption, or authorization.
- No registration proof, expiry, rate limiting, or abuse protection yet.
- No path selection or hole punching.

## Design

Four private modules behind a small flat API: `types` owns the peer capability and action types, `wire` the datagram codec, `client` and `server` the sans-IO engines. The crate root re-exports `RelayPeerId`, `RelayTransmit`, `RelayFrame`, `RelayWireError`, `RelayClientEngine` and `RelayServerEngine`.

Wire profile: one type byte (`REGISTER`/`SEND`/`RECV`), a big-endian `u32` peer-byte length, exactly that many canonical peer bytes, and for payload frames a big-endian `u32` payload length plus exactly that many payload bytes. Trailing or truncated bytes are decode errors; peer bytes that the selected peer type rejects map to `RelayWireError::InvalidPeer`.

Data flow: a client emits one `Register` transmit from `start` (exactly once per engine), then wraps peer payloads with `send_to_peer` into `Send` frames addressed to its relay endpoint. The server engine answers each decoded frame with zero or more `RelayTransmit` actions: `Register` records the sender's endpoint, `Send` forwards to the destination's registered endpoint as a `Recv` frame stamped with the source peer, `Recv` is ignored.

Invariants:

- Peer identity bytes must be canonical: encoding then decoding the same peer returns an equal peer.
- Registration claims map peer identity to the socket address the frame arrived from; a re-register overwrites the previous endpoint.
- Forwarding happens only when the sender's endpoint is registered and the destination is registered; otherwise the frame drops silently.
- Engines never perform I/O themselves; every effect is a returned `RelayTransmit` for the caller's transport.

## Current limitations

This is a temporary walking-skeleton wire profile, not the final secure relay protocol. Registrations are trusted claims and must become authenticated before production use. There is no expiry, rate limiting, or abuse protection.
