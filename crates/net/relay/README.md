# `lattice-relay-proto`

Shared sans-IO relay protocol primitive for the network domain.

## Contents

| Module | Contents |
|---|---|
| `types` | generic peer byte identity, verifier boundary, configs, budgets, transmit actions |
| `wire` | `RelayFrame<P>` datagram codec for connect hello/challenge/proof, discovery, forward, delivery and refresh |
| `client` | `RelayClientEngine<P, S>` challenge-response registration, conn_id, discovery-cache, rediscovery and refresh state |
| `server` | `RelayServerEngine<P, V, N>` bounded challenge issuance, verified registration table and connection-scoped forwarding |

## Interface

Peer identity is generic. A type only needs canonical byte conversion (`AsRef<[u8]>`, `TryFrom<&[u8]>`, `Clone`, `Ord`, `'static`); the blanket `RelayPeerId` implementation covers it. Cryptography and randomness are likewise external: the server mints challenges through an injected `NonceFill` and verifies proofs through an injected `RelayVerifier` before installing any registration; the client answers challenges through an injected `RelaySigner`. This example uses an explicit test verifier/signer pair, not real authentication:

```rust
use lattice_relay_proto::{
    RelayClientEngine, RelayClientOutput, RelayFrame, RelayServerConfig,
    RelayServerEngine, VerifyDecision,
};
use std::net::SocketAddr;
use std::time::Duration;

let relay: SocketAddr = "127.0.0.1:7400".parse().unwrap();
let source: SocketAddr = "127.0.0.1:7401".parse().unwrap();
let peer: [u8; 32] = [1; 32];

// Test-only mock: the "signature" is the nonce itself, and the verifier
// accepts exactly that. Production composes ed25519 sign/verify instead.
let signer = |nonce: &[u8; 32]| {
    let mut signature = [0u8; 64];
    signature[..32].copy_from_slice(nonce);
    signature
};
let verifier = |_peer: &[u8; 32], nonce: &[u8; 32], signature: &[u8; 64]| {
    if signature[..32] == nonce[..] { VerifyDecision::Accept } else { VerifyDecision::Reject }
};
// Test-only deterministic entropy; production fills from a CSPRNG.
let mut next = 0u64;
let nonce_fill = move |out: &mut [u8; 32]| {
    next = next.wrapping_add(1);
    out.fill(0);
    out[..8].copy_from_slice(&next.to_be_bytes());
};

let mut client = RelayClientEngine::new(peer, relay, signer);
let mut server = RelayServerEngine::with_verifier(RelayServerConfig::default(), verifier, nonce_fill);

// connect() emits a connect-hello; the server answers with a fresh challenge.
let outputs = client.connect(Duration::ZERO);
let Some(RelayClientOutput::Transmit(hello)) = outputs.first() else {
    panic!("connect emits one datagram action");
};
let frame = RelayFrame::<[u8; 32]>::decode(hello.bytes()).unwrap();
let replies = server.handle_at(source, frame, Duration::ZERO);
let challenge = RelayFrame::<[u8; 32]>::decode(replies.first().unwrap().bytes()).unwrap();

// The client signs the challenge through its injected signer and emits the proof.
let outputs = client.handle_frame(relay, challenge, Duration::ZERO);
let Some(RelayClientOutput::Transmit(proof)) = outputs.first() else {
    panic!("challenge emits the proof");
};
let frame = RelayFrame::<[u8; 32]>::decode(proof.bytes()).unwrap();
let replies = server.handle_at(source, frame, Duration::ZERO);
assert_eq!(server.registration_count(), 1);
let accept = RelayFrame::<[u8; 32]>::decode(replies.first().unwrap().bytes()).unwrap();
let outputs = client.handle_frame(relay, accept, Duration::ZERO);
assert!(matches!(outputs.first(), Some(RelayClientOutput::Registered { .. })));
assert!(client.own_conn_id().is_some());
```

This crate is independent: it does not depend on `lattice-link-contract` or a concrete Lattice `NodeId`. Composition layers choose the peer type, cryptographic verifier, signer, and entropy. Lattice currently uses link-contract `NodeId`, which implements the byte conversions, and `lattice-link-crypto`'s relay-proof helpers for the real signatures.

## Responsibilities

- Implements the CX-5/CX-12/CX-13 relay wire contract: signed connect, discovery, conn_id forwarding and refresh.
- Copies forward/delivery payload bytes verbatim and never interprets them.
- Keeps client and server decisions sans-IO, deterministic and testable: time is input, transmits are outputs.
- Bounds registration and discovery tables with explicit configuration.

## Not responsible

- No UDP socket, task, runtime, thread, lock, randomness, secret key, or clock ownership.
- No ed25519 implementation. `RelayServerEngine::new` is zero-trust and rejects all connects; production must compose a real verifier.
- No Noise, payload authentication, path selection, or hole punching.
- No reliability. Lost datagrams and forwards to dead conn_ids are silent UDP-style loss.

## Design

Four private modules sit behind a selective flat re-export. `types` owns capabilities, budgets and `RelayVerifier`; `wire` owns exact frame shapes; `client` and `server` own sans-IO protocol state.

Wire profile: one type byte, big-endian lengths/integers, canonical length-prefixed peer bytes, exact fixed-width nonce (32) and signature (64) fields, and exact-length decoding. Connect-hello carries `peer`; connect-challenge carries the exact 32-byte nonce; connect-proof carries `peer + nonce + signature`. Accept carries `conn_id: u32 + observed SocketAddr` (IPv4/IPv6 including port; IPv6 flow/scope metadata is preserved). Discovery echoes the target and reports found `conn_id` or not-found. Forward carries destination conn_id; delivery carries source conn_id. Refresh carries only the conn_id.

Server invariants:

- Challenge entropy is injected (`N: NonceFill`): the engine never touches the OS. Every connect-hello mints a fresh single-use nonce stored in a pending table keyed by `(endpoint, peer)`, bounded in count (`max_pending_challenges`) and lifetime (`challenge_ttl`); a hello beyond budget drops silently so attacker hellos never grow memory (CX-50).
- Verification is synchronous policy injection, not cryptography in this crate: `V: RelayVerifier<P>` inspects `(peer, nonce, signature)` and returns `Accept` or `Reject`. Implementations must verify the exact CX-12 preimage `lattice/1 relay-connect` followed by the nonce; the domain string belongs to the crypto implementation, which is why this boundary passes the nonce rather than a caller-assembled preimage.
- A proof consumes its pending challenge before any check: unknown, expired, repeated, mismatched, or badly signed proofs all produce `ConnectReject` with the single `InvalidProof` class — distinct answers would leak which challenges are live — and install no peer state.
- A conn_id is nonzero, relay-assigned, unique among live registrations, endpoint-scoped, and removed by `disconnect_endpoint` or refresh expiry (`registration_ttl`, advanced by caller-supplied time).
- Discovery and forwarding require a live registered source endpoint but carry no proof of peer ownership; they are relay-routing operations only (CX-5).
- A forward to an unknown/dead conn_id drops silently with no feedback. This is the deterministic choice for the dead-conn_id case left as a connectivity-spec TBD.
- Forwarding copies immutable payload bytes into `Deliver` without inspection.
- Registration replacement is deterministic: a verified connect for the same peer or same endpoint invalidates the previous conn_id before installing the new one.
- Tables are bounded by `RelayServerConfig`; when full, new non-replacing registrations receive `NoCapacity`.

Client invariants:

- The caller injects one signer (`S: RelaySigner`) at construction; the engine owns neither randomness nor secret keys and callers never supply nonces or signatures.
- `connect` emits a connect-hello; `tick(now)` retransmits the hello every `RELAY_CONNECT_RETRY` while the challenge is unanswered. When a challenge arrives the signer answers it exactly once per nonce, the proof is emitted, and `tick(now)` retransmits that proof while the accept is unanswered — the challenge is still unconsumed, so the retransmitted proof stays valid.
- Accepts are only honored while a proof is in flight, never while awaiting the challenge or disconnected; a zero conn_id never registers. Challenges while disconnected or registered are ignored.
- Acceptance stores the own conn_id, the observed external endpoint (CX-30), and a refresh deadline; `tick(now)` emits `Refresh(conn_id)` every `RELAY_KEEPALIVE` without changing the id.
- Discovery replies are accepted only while in flight. Positive results cache conn_id scoped to the current relay connection; negative results are not cached. A lost reply never wedges discovery in flight: the request is retransmitted by `tick(now)` every `RELAY_DISCOVERY_RETRY` (1 s), bounded at `max_discovery_attempts` (4) per burst, and a spent burst falls back to rediscovery-pending so the caller's next `discover` or post-connect rediscovery pass starts a fresh burst — recovery needs no network change. Discovery retransmission deadlines participate in `deadline` alongside connect retry and refresh.
- Delivered payloads expose `source_conn_id` plus `routing_peer` only when that id was resolved by the client's own discovery. This attribution is routing evidence, never authenticated identity.
- `disconnect` invalidates own and discovered conn_ids, retains only the bounded set of discovery targets, and re-runs those discoveries after the next accepted connect (CX-16/CX-27).
- `send_to_conn_id` emits a forward to a connection-scoped destination id for direct replies to a delivery source id without new discovery (CX-25). Sends to a zero id, while unregistered, or beyond the payload budget drop as ordinary UDP loss; payload bytes are never queued inside this leaf. Callers resolve ids through `discover` and `discovered_conn_id`.

## Current limitations

Nonce freshness reduces to the injected entropy: the engine mints exactly one nonce per fill, but unpredictability is the composition's responsibility — never compose a real verifier with deterministic fills outside tests. Because a nonce is strictly single-use (CX-50), a proof retransmitted after a lost accept is rejected like any repeated challenge: the client surfaces `RegistrationRejected` and the owner must reconnect from a fresh hello. Idempotent re-accept with the same conn_id is a spec-level open question, not something this crate may invent. The server expires registrations whose refresh deadline passes, but time is caller input; the engine never reads a clock. The datagram adapter cannot infer transport disconnect by itself, so the owner must call `disconnect_endpoint` when its connection abstraction closes. Dead conn_ids have no wire feedback; callers own any rediscovery policy through `discover`.
