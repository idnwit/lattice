# `lattice-link-hybrid`

Generic `DatagramIo` to `PeerLink` wiring.

## Responsibilities

- The thin owner-side pump between raw datagram events and `HybridEngine` outputs.
- Backpressure on outbound transmits and a bounded upward output queue.
- Implementing the `PeerLink` contract over any `DatagramIo`.

## Not responsible for

- Noise interpretation, path selection or QUIC.
- Owning sockets or the reactor; the owner drives `handle`/`poll_output`.
  `io_mut` lends the owner its `DatagramIo`, so it can block on that I/O's own readiness wait between pumps.

## Quick start

```rust
use lattice_hybrid_engine::{HybridConfig, HybridEngine, HybridEntropy};
use lattice_identity::NodeKey;
use lattice_link_contract::NodeId;
use lattice_link_contract::{Chain, LinkInput, LinkOutput, PeerLink, PeerState};
use lattice_link_hybrid::LinkHybrid;
use lattice_link_loopback::LoopbackNetwork;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 7400);
let relay: SocketAddr = "127.0.0.1:7401".parse().unwrap();
let peer_addr: SocketAddr = "127.0.0.1:7402".parse().unwrap();
// Seed-2 `NodeKey` id; the engines below instantiate real keys from seeds.
let peer = NodeId::from_hex(
    "8139770ea87d175f56a35466c34c7ecccb8d8a91b4ee37a25df60f5b8fc9b394",
)
.unwrap();

// Compose any `DatagramIo` (loopback here, UDP later) with the sans-IO engine.
let mut network = LoopbackNetwork::new(8);
let io = network.bind(addr, 8);
let mut draws = 0u8;
let entropy = move || {
    draws = draws.wrapping_add(1);
    let mut seed = [1; 32];
    seed[0] ^= draws;
    HybridEntropy::seeded(seed, 1, u32::from(draws)) // deterministic test entropy
};
let engine = HybridEngine::from_key(NodeKey::from_seed([1; 32]), HybridConfig { relay }, entropy);
let mut link = LinkHybrid::new(io, engine);

// `PeerLink` surface: initiation is implicit in pin plus chains, there is no
// open call; state transitions arrive via poll_output.
link.pin(Duration::ZERO, peer).unwrap();
link.add_chains(Duration::ZERO, peer, &[Chain::direct(peer_addr)])
    .unwrap();
link.handle(Duration::ZERO, LinkInput::IoReady);
let mut saw_connecting = false;
while let Some(output) = link.poll_output() {
    if let LinkOutput::Status {
        state: PeerState::Connecting,
        ..
    } = output
    {
        saw_connecting = true;
    }
}
assert!(saw_connecting);
assert_eq!(link.state(peer), Some(PeerState::Connecting));
```

## Design

One type: `LinkHybrid<D: DatagramIo>`, re-exported flat from the crate root. Internally split into the wiring/plumbing (`link.rs`: construction, the pump) and the `PeerLink` contract surface (`peer_link.rs`).

Data flow per pump cycle:

1. Flush pending transmits into the raw link; re-queue on `WouldBlock` (bounded at 64, excess dropped as ordinary UDP loss — sends never backpressure upward).
2. Drain raw datagram events into the engine as `HybridInput` (`IoReady` also supplies its monotonic `now` as a timer observation, so time-windowed state advances).
3. Drain engine outputs: `Transmit` goes to the wire, everything else goes upward as `LinkOutput` (bounded at 256, excess dropped).

`LinkInput::{Invite, PairWith}` and `LinkOutput::{Paired, Proved}` pass through to and from the engine.

The operations that can fail — `pin` and `add_chains` — surface their own `LinkError`; underlying I/O failure inside a pump is reported out-of-band as `LinkOutput::Error` rather than failing the calling operation.

Invariants: the engine never touches I/O directly; every byte in or out passes this pump. I/O errors surface once as `LinkOutput::Error`, they never panic. Any successful receive resets the error streak.

Receive-side failure streaks are surfaced rather than silently wedging the link: isolated transient `try_recv` errors stay quiet, but from the third consecutive failure on every further failure is reported as `LinkOutput::Error` — a permanently broken receive side would otherwise stop all inbound traffic with no upward signal.

## Current limitations

Composition crate used by loopback tests now and by the UDP adapter later. Relay wiring remains covered separately in `tests/relay_wiring.rs`.

Cross-crate end-to-end coverage in `tests/e2e_loopback.rs` uses real `NodeKey` identities and real Noise-authenticated direct payload delivery, plus silent-drop send semantics, pin persistence across `remove_peer`, unknown-endpoint rejection, reliable-transport composition, and the phase-2b relayed bootstrap: two links that know only each other's relayed chain exchange chains over the authenticated session, punch through with the encrypted ping, fail over and migrate to a learned direct path when the relay dies. Ping/pong measurement, addr-exchange, learned candidates, chain liveness, RTT path selection and peer-state freshness live in the engine; this wiring crate only forwards monotonic time and I/O events. Because the engine drops outbound payload until selection picks a chain, `path` reports nothing in the first instants of a fresh peer.
