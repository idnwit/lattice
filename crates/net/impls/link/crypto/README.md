# `lattice-link-crypto`

Noise control-session boundary for the hybrid peer link
(docs/specs/core/01-connectivity.md, CX-31..CX-45, simple Noise profile).

## Responsibilities

- `Noise_IK_25519_ChaChaPoly_BLAKE2s` handshake state machines, initiator and responder side (CX-31), on `snow` with this crate's own crypto resolver. The initiator's hello carries a per-peer nonzero `session_index: u32` the responder adopts for the session (CX-53); `allocate_session_index` is the pure, stateless allocator that never repeats the peer's immediately preceding index (CX-54).
- Noise key math on the node identity owned by `lattice-identity`: the static secret is the first 32 bytes of SHA-512 of the seed, clamped by X25519 at use time (CX-32), and non-contributory all-zero Diffie-Hellman aborts the handshake (CX-45). `NodeKey`, `X25519Secret`, and the validated ed25519 → X25519 image `x25519_public` (CX-44) are identity primitives consumed from `lattice-identity`, never owned here.
- Control record sealing/opening in a confirmed session: monotonic counters as AEAD nonces, a 2,048-entry replay window for unordered UDP datagrams (CX-35), typed plaintext for `CONFIRM`/`PING`/`PONG`/`ADDR_EXCHANGE`/`META` (CX-34).
- Relay connect-proof signing and verification (CX-12): `sign_relay_proof` and `verify_relay_proof` over exactly `lattice/1 relay-connect` followed by the relay's 32-byte challenge nonce, verified through the identity-owned boundary — the CX-44 validity rule first, then strict ed25519 — plus `relay_proof_decision`, the production implementation of `lattice-relay-proto`'s verifier boundary. The `relay` module is the single owner of the domain-separation string.
- Stable machine-readable error codes for the control-session boundary.

## Not responsible for

- Transport framing beyond control-session inputs/outputs: outer type bytes, the session-index routing table and `UNKNOWN_INDEX` emission, relays and hole punching are the engine's. There are no WireGuard-style mac1/mac2/cookies/trusted tags in this profile.
- Peer identity pinning policy. The boundary authenticates and validates the claimed identity (CX-32); the caller decides which peers are pinned (CX-42) by comparing the validated hello `NodeId` against its pins *before* writing the response.
- Path selection, ping cadence and addr-exchange content meaning.
- I/O, clocks and randomness. Entropy is injected per handshake: the OS in production (`Entropy::Os` with the caller's fill function), a deterministic seed in tests.

## Quick start

```rust
use lattice_identity::NodeKey;
use lattice_link_crypto::{
    ControlRecord, Entropy, Hello, NoiseControl, allocate_session_index,
};

// Entropy::Os(|| ...) in production; seeds keep tests deterministic.
let alice = NodeKey::from_seed([1; 32]);
let bob = NodeKey::from_seed([2; 32]);
let mut noise = NoiseControl;

// The initiator knows the pinned responder node id out of band (CX-42) — the
// identity→static conversion is inside `start_initiator` — and allocates a nonzero
// session index that differs from this peer's previous one (CX-53, CX-54): the
// candidate is the entropy the caller draws, zero previous when there is none.
let index = allocate_session_index(0xC0FFEE, 0);
let hello = Hello::new(alice.node_id(), 1, 1, index);
let (init_hs, init_frame) =
    noise.start_initiator(&alice, hello, &bob.node_id(), Entropy::Seeded([3; 32])).unwrap();

// The responder reads the hello, checks the pin, and only then answers.
let (resp_hs, hello) = noise.read_init(&bob, &init_frame, Entropy::Seeded([4; 32])).unwrap();
assert_eq!(hello.node(), alice.node_id()); // the validated identity is the pin input
assert_eq!(resp_hs.session_index(), index); // the responder adopts it (CX-53)
let (mut bob_session, resp_frame) = noise.write_response(resp_hs).unwrap();

let mut alice_session = noise.read_response(init_hs, &resp_frame).unwrap();
assert_eq!(alice_session.session_index(), bob_session.session_index());
let frame = alice_session.seal(&ControlRecord::Confirm).unwrap();
assert_eq!(bob_session.open(&frame).unwrap(), ControlRecord::Confirm);
```

## Design

Key types, all re-exported flat from the crate root:

- `NodeKey` / `X25519Secret` / `x25519_public` — identity primitives owned by `lattice-identity` and imported from it: the ed25519 seed, its X25519 image secret, and the validated birational image of a `NodeId` (CX-32, CX-44). `Debug` is redacted, memory is zeroized on drop where practical.
- `Entropy` — injected randomness; the crate itself never touches the OS.
- `NoiseControl` — stateless factory and codec boundary: `start_initiator`, `read_init`, `write_response`, `read_response`.
- `InitiatorHandshake`, `ResponderHandshake`, `ControlSession` — typed handshake and confirmed-session states. A handshake state is consumed by every call, so it can never be reused after an error (CX-45). Handshakes and sessions expose the adopted nonzero session index (CX-53): the responder reads it off `ResponderHandshake::session_index` before accepting, and `ControlSession::session_index` carries it on both sides.
- `allocate_session_index` — pure, stateless index allocation for rehandshakes (CX-54): the engine supplies a random candidate and the peer's previous index; there is no global state.
- `ControlRecord`, `MAX_RECORD_LEN` — typed control plaintext, bounded.
- `NoiseError` — one stable `code()` per failure class.
- `relay_proof_decision`, `verify_relay_proof`, `relay_proof_preimage`, `RELAY_CONNECT_DOMAIN`, `RELAY_NONCE_BYTES`, `RELAY_SIGNATURE_BYTES` — the relay connect-proof half of the crate: one domain string, one preimage shape, strict verification only.

Wire shapes of this profile: `INIT` is exactly 144 bytes (Noise message 1 with the
48-byte hello payload: node id 32, boot `u64` BE 8, counter `u32` BE 4, session index
`u32` BE 4 — in that order), `RESP` exactly 48 bytes (empty payload), control frames
are counter `u64` BE in the clear followed by the AEAD-sealed record. The counter is
authenticated through the transport keys and is not secret (CX-35). A zero session
index never decodes: it is malformed wire data and the responder rejects the `INIT`
as `NoiseError::Malformed` before any identity validation.

A pairing hello appends `secret` (16 bytes), a name length byte, and up to 64 UTF-8
bytes of name, so its `INIT` is 161 to 225 bytes; `is_init_len` names the valid lengths.
The block is inside the encrypted Noise payload.

Data flow: the hybrid engine feeds handshake and frame bytes in and carries frame bytes
out opaquely; this crate is the only place that interprets them.

Invariants: error codes never change once shipped; no session opens for a peer whose
hello identity is not its Noise static key's ed25519 source; no session opens for a
hello whose session index is zero; both sides of a confirmed session agree on the
initiator's session index; a replayed or tampered frame marks nothing in the replay
window; send counters never wrap.

## Current limitations

- Hello anti-replay across boots (`boot`, `counter` fields) is encoded and exposed but not enforced here: the responder's owner must persist and compare per-peer handshake counters. Snow re-handshakes are cheap; a replayed `INIT` yields a distinct session that never confirms, but the spec-level replay guard (CX-38) is the caller's for now.
- Tie-breaking of simultaneous initiation (CX-39) is the engine's, not this crate's.
- `UNKNOWN_INDEX` echoing (CX-40, CX-53's echo half), handshake budgets and rate limits (CX-43) are not implemented: routing-table ownership is the engine's.
- The engine must persist each peer's immediately preceding session index across rehandshakes and feed it to `allocate_session_index` (CX-54), and it must remember the adopted index per session to route outbound frames and to echo `UNKNOWN_INDEX`.
- Ephemeral-key copies made inside `snow` and `curve25519-dalek` are those crates' to wipe; this crate zeroizes the secrets it owns.
