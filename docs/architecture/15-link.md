# 15 — Link: authenticated peer connectivity under QUIC (L1)

Status: draft (D64, proposed). All numbers are proposed.
Owns: the boundary between `lattice-link` and `lattice-quic`, the link API and handle, QUIC over link peers, the owner model, edges, the shared harness, the delivery steps. Handshake, peers and dial flow: [16-link-handshake.md](16-link-handshake.md). NetCore: [10-netcore.md](10-netcore.md). `Node`: [12-node.md](12-node.md). Paths and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

`lattice-link` creates and authenticates peer connections itself: a signed handshake proves both NodeIds, and `accept` yields a verified NodeId.
It dials relay first, then punches to direct (D63), and falls back to the relay. A contact with no relay is reached directly, with the same handshake.
Its API is datagram-level and path-agnostic: send and receive by link peer, path status per peer, and a handle for the node's relay config.
`lattice-quic` opens QUIC only over a link peer, multiplexes streams and keeps TLS as a second layer. It names no relay, pin, probe or path.
One owner task runs both cores (D56). The D54 dial race goes. This is a behavior change, delivered as feature PRs with tests first.

## Layers

```
hosts ───────────► lattice-transport  Transport / Conn: connect(NodeId), accept, LinkStatus
                         ▲ implements
bins ──► lattice-quic    quinn-proto over link peers: connections, streams, TLS, reset key
   │                     │ PeerAddr, bytes, LinkStatus
   └───► lattice-link    handshake, relays, pins, pings, paths, select, candidates, punching
                         │ datagrams
         lattice-relay-proto  relay wire, RelayClient, PeerMsg (sans-IO)
```

Bins wire both adapters from step 5: `lattice-link` for the node's relay config and contacts, `lattice-quic` for the `Transport`. Hosts see only `lattice-transport`.

## Boundary

| `lattice-link` owns | From |
|---|---|
| `NetCore` with its tests; 10-netcore.md rules unchanged | `lattice-quic` `core::netcore` |
| Registrations, relay id checks, relay statuses, the home relay | `netcore/relays.rs`, `api.rs` (`HomeRelayHandle`, `relay_statuses`) |
| Handshake, link peers, `PeerAddr`s (16-link-handshake.md) | `core/vaddr.rs`, new |
| Dial flow, classification, `DIAL_BUDGET`, `Reached` (was `Dialed`) | `node/relay.rs`, `api/at.rs`; `api/race.rs` is deleted |
| Demux, `SEND`/`RECV` wrap, admission | `node/route.rs`, `Node::known_source` |
| Paths, peer ping, `select`, candidates, punching (D58, D63) | 13-path-control.md |
| UDP socket shell, LAN list, `advertise_ip`, `local_addr` | `owner.rs`, `advertise.rs`, `api.rs` |
| Contacts: relay or direct `host:port` per NodeId, from `reach` | `QuicTransport::add_peer`, `add_peer_relay` |
| Node config: `LinkConfig::relay`, `direct`, `direct_lan` | `QuicConfig::new`, `direct`, `direct_lan` |

| `lattice-quic` keeps | Notes |
|---|---|
| `Node`: quinn-proto endpoint, connections, streams, read credit, reuse (D4), drain | Every remote address is a `PeerAddr` |
| Poke and warp (D61) | `poke` comes from the link's status |
| TLS 1.3 with raw public keys, the reset key, seeded CIDs | TLS NodeId must equal the link peer's NodeId |
| Owner loop, handles, `Pull` | It also drains the `LinkPort` |
| `QuicTransport::start(parts)` | Takes the key and socket from `LinkParts` |

## QUIC over link peers

15. Dial: `connect(NodeId)` asks the link for a session (rule 19), then calls `Endpoint::connect` to the peer's `PeerAddr` with TLS pinned to that NodeId. The Initial goes right behind `HELLO_DONE` (16-link-handshake.md, rule 12).
16. Accept: the link delivers QUIC only from paths of peers with a session, as from their `PeerAddr`. An Initial from one opens an inbound connection. `accept` yields the link's NodeId; a TLS key for another NodeId closes the connection with `transport.identity_mismatch`.
17. Every endpoint answer (stateless reset, refusal, version negotiation) goes to a `PeerAddr`. `Node` hands it to `LinkCore::send`, which sends it on the peer's current path. An answer to a removed peer is dropped.
18. A restart of either side resets the old connection within 1 s plus 4 RTTs (16-link-handshake.md, rule 26).
19. `connect(NodeId)` uses the peer's session when one exists (a dialed or accepted peer). Else it reaches the contact the link holds for that NodeId (from an earlier `reach`). With neither, it fails at once with `transport.unreachable`.

## Link API

Sans-IO `LinkCore`, one caller: `Node`, in the owner task. Every call takes `&mut self`.

| Call | Meaning |
|---|---|
| `new(key, LinkConfig, seeds)` | Home relay or none, direct-only mode, nonce and cookie seeds |
| `handle(now, wall, input) -> Option<Delivery>` | `Datagram{from, bytes}`, `Timer`, `NetworkChanged`, `SendFailed{to, kind}`. QUIC comes back as `Delivery{peer: PeerAddr, range}` |
| `send(now, peer, bytes) -> Option<Transmit>` | Wraps `bytes` on the peer's current path at once; `None` drops it |
| `poll_transmit(now) -> Option<Transmit>` | Registrations, keepalives, handshakes, `NO_SESSION`, pings, candidates, punch pings |
| `poll_output() -> Option<LinkOutput>` | `Status{peer, status: LinkStatus, poke}`, `Session{call, Result<PeerAddr>}`, `Reply{call, LinkReply}`, `Relays(Vec<RelayStatus>)` |
| `session(now, call, node)` | A session for `node` (rule 19); answered by `Session` |
| `command(now, call, LinkCall)` | An opaque `LinkHandle` request; answered by `Reply` |
| `hold(now, peer)`, `release(now, peer)` | A QUIC connection on `peer` is up or gone (16-link-handshake.md, rule 16) |
| `node_of(peer)`, `status(peer)`, `deadline()` | Lookups; `status` seeds a new connection (12-node.md, rule 12) |

`Node` passes every `LinkCall` to `command` and every `LinkReply` back to its oneshot unread: it never matches on `Reach` or `SetHome`. `LinkOutput` avoids the deck's `LinkEvent` (10-netcore.md › Link). `Status` reuses `LinkStatus`, so `Conn::status_changed` passes it up unchanged.

## Handle

`LinkHandle` (in `lattice-link`) serves the node's operator: `set_home`, the home and per-relay statuses, `reach(contact, pin) -> Reached{relay_id, kind}`, `local_addr`, `advertise_ip`. Bins hold it: `latticed` and the deck keep the pins and the relay config.

Chosen over growing `Transport`: hosts need only `connect`, `accept` and `LinkStatus`, and relay config in the contract would put relays above L1 again. `Transport::network_changed` stays in the contract; the deck host calls it.

`LinkHandle` holds a bounded `mpsc::Sender<LinkCall>` with a oneshot per call, and `watch` receivers. The other ends, the `LinkPort`, go to the one owner task. `lattice_link::bind(LinkConfig)` binds the socket and returns `(LinkParts, LinkHandle)`. `QuicTransport::start(parts)` spawns the owner.

## Owner model

One owner task for both cores (D56): `Node` holds `LinkCore` as a field and drains the `LinkPort`. Two tasks over bounded `mpsc` were rejected:

1. A transmit is wrapped on the path the link holds when it is pulled (12-node.md, rule 10). A channel ages packets behind it.
2. Backpressure is the held datagram (12-node.md, rule 5). A channel buffers instead.
3. A poke and its warp act in the step of the `PEER_PONG` (S11, D61). A second task adds a hop and an order the harness cannot fix.
4. `hold`, `status` at a handshake and endpoint answers would become round trips with races.
5. The same inputs give the same outputs only with one order of events (12-node.md, invariant 14).

## Identity

| Key use | Crate | Context |
|---|---|---|
| Link handshake | `lattice-link` | `lattice/1 link hello ok`, `lattice/1 link hello done` |
| `CANDIDATES` (D63) | `lattice-link` | `lattice/1 candidates`; trusted under the session's NodeId |
| `REGISTER` | `lattice-link` through `RelayClient` | Relay rule 17 |
| TLS raw public key | `lattice-quic` | ALPN `lattice/1`; must equal the link NodeId |
| Stateless reset key | `lattice-quic` | `lattice/1 quic stateless reset` |

Both crates hold one immutable `Arc<NodeKey>`. The invite secret stays a pairing secret (specs/01-pairing.md); the link never sees it.

## Edges

| Step | `brickie` (`net` level unless named) | `deny.toml` |
|---|---|---|
| 1 | brick `link`; rules and links `link -> relay-proto`, `link -> transport`, `quic -> link`. `quic -> relay-proto` stays | `lattice-link`: wrappers `lattice-quic`. `lattice-relay-proto`: add `lattice-link`. `lattice-transport`: add `lattice-link` |
| 4 | — | `tokio`: add `lattice-link` (its first tokio code, the socket shell) |
| 5 | export `link`; root links `latticed -> net/link`, `deck -> net/link`; `hosts -> net/link` `--scope test` (`deck-core` relay and restart tests) | `lattice-link`: add `latticed`, `lattice-deck` |
| 6 | drop `quic -> relay-proto` (rule and link) | `lattice-relay-proto`: wrappers `lattice-link`, `lattice-relay` |

`quinn-proto` stays `lattice-quic` only, so the link never reaches QUIC. The link's `core` module imports no tokio, socket or clock (test `core_has_no_io_imports`) and takes the strict-tier lints. Budget: TBD 6.

## Harness

One shared test support: `lattice-link` feature `harness`, enabled only by dev-dependencies (`lattice-link`'s own tests, `lattice-quic`'s, `lattice-deck-core`'s). It adds no dependency and is reached through the edges above.

- `harness::Pipe`: the fake datagram pipe with in-process `RelayEngine`s (delays, drops, rewrites, send errors), sans-IO. From step 3.
- `harness::UdpRelay`: a tokio UDP loop around `RelayEngine`, for real-socket tests. From step 6; it replaces the loops in `lattice-quic` `tests/support/mod.rs` and `tests/relay_connect.rs`.

| Tests | Crate |
|---|---|
| `NetCore` sequences: S1–S3, S5–S7, S10, S12, ping and path rules | `lattice-link` |
| Handshake, peers, admission, dial flow, punching, injected candidates (16-link-handshake.md › Invariants) | `lattice-link`, two `LinkCore`s on the `Pipe` |
| Two `Node`s on the `Pipe`: 12-node.md invariants, S4, S8, S9, S11, warp, restarts | `lattice-quic` |
| Real UDP: direct and relay connect, dial flow end to end | `lattice-quic` `tests/`, `lattice-deck-core` `tests/` on `UdpRelay` |

## Steps

Each step is one PR that builds, passes, and keeps `brickie check` and `cargo deny check bans` green. Its new tests land first, RED (.rules/verification.md, rule 4). No step uses an item a later step adds.

| # | PR | Content | Tests first |
|---|---|---|---|
| 0 | `docs` | D64, 15 and 16; fresh-context review | — |
| 1 | `refactor(link)` | Create `lattice-link`; move `NetCore`, `vaddr`, `Nonces`, `MAX_PEERS`, `same_endpoint` with their tests. `Node` calls them as before | Moved tests pass unchanged |
| 2 | `feat(relay)` | `HELLO`, `HELLO_RETRY`, `HELLO_OK`, `HELLO_DONE`, `NO_SESSION` in `PeerMsg`; signing and checks | Layouts, roundtrip proptest, sizes, decode fuzz seeds |
| 3 | `feat(link)` | Sessions in `LinkCore`: handshake, budgets, cookie, peers, holds, eviction, `NO_SESSION`, dial flow, contacts. `harness::Pipe`; the `lattice-quic` harness moves onto it | 16-link-handshake.md invariants 1–8, 10 |
| 4 | `refactor(link)` | Socket shell (`LinkSocket`: bind, receive, send error kinds, LAN list) into `lattice-link`; the owner loop uses it | Owner tests unchanged |
| 5 | `feat(link)` | `LinkHandle`, `LinkPort`, `LinkConfig`, `lattice_link::bind`, `QuicTransport::start`. Bins move off `QuicConfig`, `HomeRelayHandle`, `relay_statuses`, `add_peer_relay`, `advertise_ip`, `local_addr`. Relay types move (TBD 4). Behavior unchanged: the race still runs through `QuicTransport::dial_at` | Bins' relay and pin tests through the handle |
| 6 | `feat(quic)!` | QUIC only over link peers (rules 15–19); endpoint answers through `LinkCore::send`. Deleted from `lattice-quic`: the race, `Probe`, `DialRelay`, `ProbeAnswer`, `dial_at`, `Dialed`, `DIAL_BUDGET`, `add_peer`. Callers move to `LinkHandle::reach` and `Transport::connect`: `bins/latticed/src/pair.rs`, `bins/deck/src/net.rs`, `crates/hosts/deck-core/tests/relay.rs`. `harness::UdpRelay` replaces `lattice-quic`'s relay loops. Spec rule 19b takes effect | `an_unauthenticated_initial_opens_no_connection`, `a_stateless_reset_reaches_a_relay_peer`, invariant 9 of 16-link-handshake.md, `a_tls_key_other_than_the_link_peer_closes`; dial rule tests replaced by the dial flow tests |
| 7+ | `feat(link)` | M2.5 per D63, only in `lattice-link`: path list, `select`, signed `CANDIDATES` under the session's NodeId, punch rounds | 13-path-control.md › Test plan, S9 |

Step 3 adds code whose production caller lands in step 6; its tests are its callers.

## Open questions

1. TBD (pending the owner): how the dialer learns what answers at a contact's `host:port` (16-link-handshake.md, rule 29). Options: (a) one flight of the relay leg and a `HELLO`; (b) mark a direct contact in the address (changes D54 and invites); (c) relay first, then a `HELLO` after the budget (5 s for every relay-`none` worker). Recommended: (a): no QUIC leg, one RTT.
2. ~~TBD: `NO_SESSION`?~~ Resolved: yes, unsigned and rate-limited (16-link-handshake.md, rules 23–26).
3. TBD: should a relay-mode node answer a raw `HELLO` from any source (direct reach on a LAN)? Recommended: no; 16-link-handshake.md, rule 21 keeps today's exposure.
4. TBD: move `HomeRelay`, `RelayStatus`, `Registration`, `RelayError` from `lattice-transport` to `lattice-link` in step 5? Only bins and `deck-core` tests use them. Recommended: yes.
5. ~~TBD: trust `CANDIDATES` after a TLS callback?~~ Resolved: the link handshake authenticates the NodeId.
6. TBD: `lattice-link` budget. Options: (a) size after step 6 plus 15%; (b) plus the M2.5 growth, signed off once. Recommended: (b), about 4,000 lines, re-measured after M2.5.
7. TBD: link-level allowlist before a `PeerAddr`? Pairing needs unknown NodeIds; hosts authorize after `accept`, and rule 17's bounds cap the cost. Recommended: no.
