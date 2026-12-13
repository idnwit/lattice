# `lattice-relay-udp`

Generic relay-server wiring over UDP-style datagram links.

## Responsibilities

- Drives the sans-IO `RelayServerEngine` over any `DatagramIo` implementation.
- `pump` drains currently available datagrams, decodes relay frames, feeds source endpoint plus frame to the engine, and sends resulting transmits.
- Exposes `engine_mut` so the owner can apply explicit connection disconnect/ejection policy.
- Verifier-agnostic: the proof verifier is injected by the owner. The production verifier is `lattice-link-crypto`'s `relay_proof_decision`, composed by the binary that owns keys; tests inject their own mocks. This crate ships no accept-all verifier.

## Not responsible

- Does not own a socket type, runtime, task, timer, or clock.
- Does not decide verification, forwarding, conn_id, or registration policy; that lives in `lattice-relay-proto`.
- Does not authenticate peers itself and provides no verifier. Production composition must install a real ed25519 `RelayVerifier`; the default `RejectAllVerifier` accepts nothing, and any accept-all mock must never leave test code.
- Does not retransmit or queue; malformed frames and partial or would-block sends drop.
- Cannot infer UDP connection loss by itself; the owner must call `disconnect_endpoint` when its connection abstraction closes.

## Design

One type, `RelayServer<D: DatagramIo, P, V>`, pairs a caller-provided datagram link with `RelayServerEngine<P, V>`. `pump(now)` is non-blocking and sans-runtime: the caller supplies monotonic time for registration expiry. The verifier `V` is always caller-injected; this crate deliberately exposes no accept-all proof verifier, so wiring tests define their own local mocks.

It loops `try_recv` until empty, skips non-datagram events and undecodable frames, counts each engine reply accepted as `Sent`, and propagates real send-side `LinkIoError` failures. All protocol decisions remain in the engine, so malformed input cannot create registration state.

## Quick start

Loopback shows the wiring without sockets. The verifier below is a local accept-all closure — a wiring mock, not real authentication — and the nonce fill is deterministic test entropy; production fills from a CSPRNG and installs `lattice-link-crypto`'s `relay_proof_decision`:

```rust
use bytes::Bytes;
use lattice_link_contract::{DatagramIo, Transmit};
use lattice_link_loopback::LoopbackNetwork;
use lattice_relay_proto::{RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision};
use lattice_relay_udp::RelayServer;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let endpoint = |port| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
let relay_addr = endpoint(9_000);
let client_addr = endpoint(9_001);

let mut network = LoopbackNetwork::new(8);
let relay_io = network.bind(relay_addr, 8);
let mut client_io = network.bind(client_addr, 8);
let mut next = 0u64;
let nonce_fill = move |out: &mut [u8; 32]| {
    next = next.wrapping_add(1);
    out.fill(0);
    out[..8].copy_from_slice(&next.to_be_bytes());
};
// Wiring mock, not authentication: accepts every proof unchecked.
let accept_all =
    |_: &[u8; 32], _: &[u8; 32], _: &[u8; 64]| VerifyDecision::Accept;
let engine = RelayServerEngine::<[u8; 32], _, _>::with_verifier(
    RelayServerConfig::default(),
    accept_all,
    nonce_fill,
);
let mut server = RelayServer::new(relay_io, engine);

// Connect-hello; the relay mints the challenge, the proof answers it.
client_io.try_send(&Transmit::new(
    relay_addr,
    RelayFrame::ConnectHello { peer: [7; 32] }.encode(),
))?;
network.pump();
server.pump(Duration::ZERO)?;
network.pump();
let mut accepted = false;
while let Some(event) = client_io.try_recv()? {
    let lattice_link_contract::DatagramEvent::Datagram { bytes, .. } = event else {
        continue;
    };
    let Ok(RelayFrame::ConnectChallenge { nonce }) = RelayFrame::<[u8; 32]>::decode(&bytes) else {
        continue;
    };
    client_io.try_send(&Transmit::new(
        relay_addr,
        RelayFrame::ConnectProof {
            peer: [7; 32],
            nonce,
            signature: [0; 64],
        }
        .encode(),
    ))?;
    accepted = true;
}
assert!(accepted);
network.pump();
server.pump(Duration::ZERO)?;
assert_eq!(server.engine().registration_count(), 1);
# Ok::<(), lattice_link_contract::LinkIoError>(())
```

## Current limitations

The wiring leaf has no owned clock, NAT-loss detector, or backpressure recovery, and it cannot mint production entropy itself: the engine's `NonceFill` is injected by the composing binary, exactly like the verifier. Wiring tests exercise the pump with their own local accept-all mock closures; such a mock is never authentication and is never part of this crate's API. The real ed25519 composition is proven end to end at the engine level in `lattice-link-crypto`'s relay-proof tests.
