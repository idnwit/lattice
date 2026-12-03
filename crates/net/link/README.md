# lattice-link

Peer connectivity under QUIC: relay registrations, peer pings, paths and virtual peer
addresses. The L1 adapter that `lattice-quic` runs over (D64).

## Responsibilities

- [`NetCore`]: the sans-IO connection core of a node. It owns the relay registrations (home
  plus each dialed peer's relay), the path of every peer with the peer ping, and wake
  detection (10-netcore.md, 13-path-control.md; D55, D58).
- [`VirtualAddrs`]: one stable virtual address per peer NodeId, what QUIC sees instead of a
  real path (01-transport.md, Paths rules 8–9).
- [`Nonces`]: `REGISTER` nonces from the OS CSPRNG, or from a seed in tests.
- [`MAX_PEERS`], [`same_endpoint`]: the peer bound and address equality both maps use.
- [`LinkCore`]: the sans-IO link of D64 (16-link-handshake.md). It drives the Noise_IK
  handshakes, `mac1`, `mac2` and cookies, the handshake shares and the sessions of
  `lattice-link-session`, and owns the `tag` check, link peers with their [`PeerAddr`]s,
  holds, grace and eviction, rekeys and key life, `UNKNOWN_INDEX`, and the dial flow ([`LinkCall::Reach`]: a probe and an `INIT` in one
  flight, `REGISTER` only after a matching `COOKIE`). [`Entropy`] is the OS in production and
  a seed in tests.
- [`bind`] and [`LinkHandle`]: the bins' side of the link (15-link.md › Handle). `bind`
  takes a [`LinkConfig`] (relay, direct, or direct on the LAN), binds the socket and returns
  the [`LinkParts`] that `QuicTransport::start` runs on, with a cloneable handle:
  `set_home`, `home` and `relay_statuses`, `trust`, `local_addr` and `advertise_ip`. The
  handle reaches the owner task through the [`LinkPort`].
- [`HomeRelay`], [`RelayStatus`], [`Registration`], [`RelayError`]: where a node registers
  and how each registration stands (`docs/specs/02-connectivity.md` › Relay status; moved
  from `lattice-transport`).
- [`LinkSocket`]: the socket shell, the node's one UDP socket on tokio. It binds, receives,
  and sorts each send into [`Sent`]: done, `WouldBlock` (the owner holds the datagram) or a
  failure with its error kind (a lost packet, 12-node.md, rule 7). The owner loop of
  `lattice-quic` drives it (15-link.md, step 4).

Owner docs: `docs/architecture/15-link.md` (crate boundary, steps),
`docs/architecture/10-netcore.md`, `docs/architecture/13-path-control.md`.

Not responsible for:

- QUIC. Only `lattice-quic` names `quinn-proto` types; its `Node` is the one caller of
  [`NetCore`] and [`LinkCore`] (D56), and its owner task drains the [`LinkPort`].
- The relay wire and the registration FSM: `lattice-relay-proto`.
- The session crypto: the `CryptoResolver` on `snow`, the handshake messages, the handshake
  budget, sessions and their replay window live in `lattice-link-session`.
- Clocks and randomness, and I/O beyond the socket shell. Every event carries `now` and
  `wall`; the owner task of `lattice-quic` drives the [`LinkSocket`].

[`LinkCore`] is inert in production until D64 step 6: `Node` never routes a datagram to it;
only `trust` reaches it. `set_home` still goes to [`NetCore`], and `reach` joins the handle
in step 6 (15-link.md › Handle).
The LAN list (12-node.md, rule 19a) lands with M2.5.

## Design

- One caller, one event at a time through `&mut self`: [`NetCore::handle`] takes an
  [`Event`] and returns a [`Step`] of [`Action`]s and, for a `RECV` of QUIC, the packet's
  source and range. [`NetCore::deadline`] says when the next `Tick` is due.
- [`Status`] is a peer's route and health from pings; `lattice-quic` turns it into
  `LinkStatus` and pokes.
- The `core` module imports no async runtime, socket or clock (test
  `core_has_no_io_imports`; .rules/verification.md, rule 2). The async socket shell lives
  apart, in the `socket` module.

- [`LinkCore`] takes the same shape: [`LinkCore::handle`] takes an [`Input`] and returns a
  [`Delivery`] for QUIC from a link peer; [`LinkCore::poll_transmit`] and
  [`LinkCore::poll_output`] drain what it wants sent and told; `command` and `session` take a
  [`CallId`] that the answer names. Its `link` module root denies indexing, unchecked
  arithmetic and truncating casts (15-link.md › Edges, strict tier).

Feature `harness` (dev-dependencies only) adds test views of `NetCore`'s state for the
`Node` harness tests of `lattice-quic`, and `harness::Pipe`: a fake datagram pipe between
`LinkCore`s with in-process `RelayEngine`s, delays, drops, rewrites and send errors
(15-link.md › Harness).

## Usage

```rust
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::{Event, NetCore, Nonces, VirtualAddrs};
use std::sync::Arc;
use std::time::Duration;

let key = Arc::new(NodeKey::from_secret(SecretKeyBytes::new([1; 32])));
let mut core = NetCore::new(key.clone(), None, Nonces::seeded([7; 32]));
let step = core.handle(Duration::ZERO, 1_700_000_000_000, Event::NetworkChanged);
assert!(step.actions.is_empty(), "no relay, no peer: nothing to send");

let mut vaddrs = VirtualAddrs::default();
let addr = vaddrs.addr_of(key.node_id()).expect("room for a peer");
assert_eq!(vaddrs.node_at(addr), Some(key.node_id()));
```
