# lattice-link

Peer connectivity under QUIC: relay registrations, sessions, link peers and pings. The L1
adapter that `lattice-quic` runs over (D64).

## Responsibilities

- [`LinkCore`]: the sans-IO link of D64 (16-link-handshake.md). It owns the relay
  registrations (home plus each reached peer's relay) and drives the Noise_IK handshakes,
  `mac1`, `mac2` and cookies, the handshake shares and the sessions of
  `lattice-link-session`. It owns the `tag` check, link peers with their [`PeerAddr`]s,
  holds, grace and eviction, rekeys and key life, `UNKNOWN_INDEX`, and the dial flow
  ([`LinkCall::Reach`]: a probe and an `INIT` in one flight, `REGISTER` only after a
  matching `COOKIE`). Held peers get pings as session records, with RTT, health and pokes
  (13-path-control.md). [`Entropy`] is the OS in production and a seed in tests.
- [`MAX_PEERS`], [`FailKind`]: the peer bound and the kind of a send error.
- [`bind`] and [`LinkHandle`]: the bins' side of the link (15-link.md › Handle). `bind`
  takes a [`LinkConfig`] (relay, direct, or direct on the LAN), binds the socket and returns
  the [`LinkParts`] that `QuicTransport::start` runs on, with a cloneable handle:
  `reach`, `set_home`, `home` and `relay_statuses`, `trust`, `local_addr` and
  `advertise_ip`. The
  handle reaches the owner task through the [`LinkPort`].
- [`HomeRelay`], [`RelayStatus`], [`Registration`], [`RelayError`]: where a node registers
  and how each registration stands (`docs/specs/02-connectivity.md` › Relay status; moved
  from `lattice-transport`).
- [`LinkSocket`]: the socket shell, the node's one UDP socket on tokio. It binds, receives,
  and sorts each send into [`Sent`]: done, `WouldBlock` (the owner holds the datagram) or a
  failure with its error kind (a lost packet, 12-node.md, rule 7). The owner loop of
  `lattice-quic` drives it (15-link.md, step 4).

Owner docs: `docs/architecture/15-link.md` (crate boundary, steps),
`docs/architecture/16-link-handshake.md`, `docs/architecture/13-path-control.md`.

Not responsible for:

- QUIC. Only `lattice-quic` names `quinn-proto` types; its `Node` is the one caller of
  [`LinkCore`] (D56), and its owner task drains the [`LinkPort`].
- The relay wire and the registration FSM: `lattice-relay-proto`.
- The session crypto: the `CryptoResolver` on `snow`, the handshake messages, the handshake
  budget, sessions and their replay window live in `lattice-link-session`.
- Clocks and randomness, and I/O beyond the socket shell. Every event carries `now` and
  `wall`; the owner task of `lattice-quic` drives the [`LinkSocket`].

Since D64 step 6 every datagram the node reads goes through [`LinkCore`], and QUIC runs only
over link peers (15-link.md, rules 15–19). Since step 7 (M2.5) each peer has a path list
and a current path that `select` picks every tick (13-path-control.md, rules 21–25):
connected peers swap `CANDIDATES` records and punch to direct paths, and fall back to the
relay when one dies (rules 26–36). QUIC sees one [`PeerAddr`] and never learns the path.
[`Lan`] lists the LAN candidates in the socket shell (`if-addrs`, rule 26); the owner hands
them to [`LinkCore::set_lan`].

## Design

- One caller, one event at a time through `&mut self`: [`LinkCore::handle`] takes an
  [`Input`] and returns a [`Delivery`] for QUIC from a link peer;
  [`LinkCore::poll_transmit`] and [`LinkCore::poll_output`] drain what it wants sent and
  told; [`LinkCore::deadline`] says when to call it again. `command` and `session` take a
  [`CallId`] that the answer names.
- The `core` module imports no async runtime, socket or clock (test
  `core_has_no_io_imports`; .rules/verification.md, rule 2). The async socket shell lives
  apart, in the `socket` module. Its `link` module root denies indexing, unchecked
  arithmetic and truncating casts (15-link.md › Edges, strict tier).

Feature `harness` (dev-dependencies only) adds `harness::Pipe`, a fake datagram pipe between
`LinkCore`s with in-process `RelayEngine`s, delays, drops, rewrites and send errors;
`harness::MemRelay` and `harness::UdpRelay`, an in-memory and a real UDP relay; and
`harness::frames`, relay frame helpers for `lattice-quic`'s node tests (15-link.md ›
Harness).

## Usage

```rust
use lattice_key::{NodeKey, SecretKeyBytes};
use lattice_link::{Entropy, Input, LinkCore};
use std::sync::Arc;
use std::time::Duration;

let key = Arc::new(NodeKey::from_secret(SecretKeyBytes::new([1; 32])));
let mut core = LinkCore::new(key, None, Entropy::Seeded([7; 32])).expect("a boot id");
let delivered = core.handle(Duration::ZERO, 1_700_000_000_000, Input::NetworkChanged);
assert!(delivered.is_none());
assert!(core.poll_transmit(Duration::ZERO).is_none(), "no relay, no peer: nothing to send");
```
