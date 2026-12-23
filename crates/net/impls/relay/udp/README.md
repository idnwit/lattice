# `lattice-relay-udp`

Generic relay-server wiring over UDP-style datagram links, and `UdpRelayLoop`, the one relay event loop that the `lattice-relay` binary and the development `lattice relay run` share (`docs/specs/operations/04-relay.md` RB-11 to RB-13).

## Responsibilities

- Drives the sans-IO `RelayServerEngine` over any `DatagramIo` implementation.
- `pump` drains currently available datagrams, decodes relay frames, feeds source endpoint plus frame to the engine, and sends resulting transmits.
- `UdpRelayLoop` owns one tokio UDP socket and the loop's monotonic clock. Each turn blocks on the first of a shutdown future, socket readiness, or the engine's `next_deadline`; it never polls on a tick, so an idle relay never wakes (RB-11, RB-12). A turn handles at most `MAX_DATAGRAMS_PER_TURN` (64) datagrams through `pump_batch`, refreshes its clock, and yields to the runtime when the socket is not drained, so a flood never hides a stop signal or freezes expiry. `wakeups()` counts turns, so tests prove idleness without measuring CPU time.
- Sends the at most one datagram the engine returns, and logs a refused registration at `DEBUG` (RB-8, RB-18).
- Verifier- and MAC-agnostic: the owner injects both. Production composes `lattice-link-crypto`'s `relay_proof_decision` and `relay_nonce_mac`; tests inject mocks. This crate ships neither.

- `UdpRelayLoop::snapshot_requests` gives a handle that asks the running loop for a read-only snapshot, for the status page.

## Not responsible

- `RelayServer` owns no socket type, runtime, task, timer, or clock. `UdpRelayLoop` owns a socket and a clock but no runtime: the caller runs it inside a tokio runtime with I/O and time enabled, and decides when to stop through the shutdown future (signals stay with the binary).
- Does not decide verification, forwarding, bounds, or registration policy; that lives in `lattice-relay-proto`.
- Does not authenticate peers itself. Production composition must install a real ed25519 `RelayVerifier`; any accept-all mock must never leave test code.
- Does not retransmit or queue; malformed frames and partial or would-block sends drop. In `UdpRelayLoop` a send that fails for one destination, and ICMP feedback about one earlier send, are datagram loss too: they affect only their own request (RB-13). Only a failure of the socket itself ends the loop.
- Never logs payload bytes (LG-15): a dropped datagram is a `DEBUG` event with its source, length, and error class (RB-18).

## Design

One type, `RelayServer<D: DatagramIo, P, V, M>`, pairs a caller-provided datagram link with `RelayServerEngine<P, V, M>`. `pump(now)` is non-blocking and sans-runtime: the caller supplies monotonic time.

It loops `try_recv` until empty, skips non-datagram events and undecodable frames, counts each engine reply accepted as `Sent`, and propagates real send-side `LinkIoError` failures.

## Quick start

Loopback shows the wiring without sockets. The verifier and MAC below are test mocks, not cryptography:

```rust
use lattice_link_contract::{DatagramEvent, DatagramIo, Transmit};
use lattice_link_loopback::LoopbackNetwork;
use lattice_relay_proto::{RelayFrame, RelayServerConfig, RelayServerEngine, VerifyDecision};
use lattice_relay_udp::RelayServer;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let endpoint = |port| SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
let relay_addr = endpoint(9_000);
let worker_addr = endpoint(9_001);

let mut network = LoopbackNetwork::new(8);
let relay_io = network.bind(relay_addr, 8);
let mut worker_io = network.bind(worker_addr, 8);
let accept_all = |_: &[u8; 32], _: &[u8; 32], _: &[u8; 64]| VerifyDecision::Accept;
let engine = RelayServerEngine::<[u8; 32], _, _>::new(
    RelayServerConfig::default(),
    accept_all,
    |_: &[u8]| [1; 32],
);
let mut server = RelayServer::new(relay_io, engine);

// A register with the right nonce installs; every register is challenged.
let register = RelayFrame::Register {
    peer: [7; 32],
    nonce: [1; 32],
    signature: [0; 64],
};
worker_io.try_send(&Transmit::new(relay_addr, register.encode()))?;
network.pump();
server.pump(Duration::ZERO)?;
network.pump();
let Some(DatagramEvent::Datagram { bytes, .. }) = worker_io.try_recv()? else {
    unreachable!("the relay answers");
};
assert!(matches!(
    RelayFrame::<[u8; 32]>::decode(&bytes),
    Ok(RelayFrame::Challenge { .. })
));
assert_eq!(server.engine().registration_count(), 1);
# Ok::<(), lattice_link_contract::LinkIoError>(())
```

## Current limitations

The wiring leaf has no owned clock or backpressure recovery, and cannot mint a boot secret itself. The real ed25519 composition is proven at engine level in `lattice-link-crypto`'s relay-proof tests.
