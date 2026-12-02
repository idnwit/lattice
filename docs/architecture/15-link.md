# 15 — Link: authenticated peer connectivity under QUIC (L1)

Status: draft (D64, proposed). All numbers are proposed.
Owns: `lattice-link`: the link handshake, link peers and their addresses, the dial flow, the boundary with `lattice-quic`, the link API and handle, the owner model, the shared harness, the delivery steps. NetCore rules: [10-netcore.md](10-netcore.md). `Node` rules: [12-node.md](12-node.md). Paths, `select` and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

`lattice-link` creates and authenticates peer connections itself. A signed hello proves each side's NodeId; `accept` yields a verified NodeId.
It dials relay first, then punches to direct (D63), and falls back to the relay. A contact with no relay is dialed directly, with the same hello.
Its API is datagram-level and path-agnostic: send and receive by link peer, path status per peer, a handle for the node's relay config.
`lattice-quic` opens QUIC only over a link peer, multiplexes streams and keeps TLS as a second layer. It names no relay, pin, probe or path.
One owner task runs both cores (D56). The D54 dial race goes. This is a behavior change, delivered as feature PRs.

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

Bins wire both adapters: `lattice-link` for the node's relay config and contacts, `lattice-quic` for the `Transport`. Hosts see only `lattice-transport`.

## Link handshake

Three peer control messages, `0x33`–`0x35`, raw on a direct path or inside `SEND`/`RECV`. The relay binary does not change: it forwards `SEND` payloads unread and drops raw `0x30`–`0x3F` (Relay rule 5).

```
HELLO      [0x33][dst node_id 32][nonce 16][pad 88]                                  137 bytes
HELLO_OK   [0x34][src node_id 32][nonce 16][cookie 16][ts 8][sig 64]                 137 bytes
HELLO_DONE [0x35][src node_id 32][dst node_id 32][nonce 16][cookie 16][sig 64]       161 bytes
sig (HELLO_OK)   = ed25519(responder key, "lattice/1 link hello ok" || nonce || cookie || ts)
sig (HELLO_DONE) = ed25519(initiator key, "lattice/1 link hello done" || dst || nonce || cookie || sig of HELLO_OK)
```

1. The initiator sends `HELLO` to the node id it means: `dst`, from the contact `udp://<node id>@host:port`. `HELLO` names no initiator and carries no signature, so a relay or a wrong host learns nothing of the dialer.
2. The responder answers only when `dst` is its own NodeId. It keeps no state: `cookie` = first 16 bytes of `blake3::keyed_hash(secret, bucket || source || nonce)`. `source` is the datagram's `ip:port`, or the relay address and `RECV` `src` on a relay path. `bucket` = `unix_secs / 30`; a cookie is valid in its bucket and the next, as Relay rule 19.
3. The initiator accepts a `HELLO_OK` only when `nonce` is one of its pending ones and `sig` verifies under `dst`. It then sends `HELLO_DONE`.
4. The responder checks, cheapest first: the cookie for this source, `dst` is itself, then `sig` under `src`. On a relay path `src` must equal the `RECV` `src`. Only then does it create or update the link peer. A failure drops the message whole and creates nothing.
5. Each side then holds a link session with the peer's NodeId, on the path the handshake ran. `HELLO_OK` and `HELLO` are the same size, so the responder never amplifies (Relay rule 23).
6. Rate limit: a responder answers at most 10 `HELLO` per second per source, burst 20. Sources are IPv4 addresses, IPv6 /48s, or the `src` of a relay path. At most 4,096 sources are tracked; a new one evicts the least recently used.
7. TBD: 1 RTT for the link plus 1 RTT for QUIC. Should the initiator send its QUIC Initial right behind `HELLO_DONE` (the responder drops it until the session exists, quinn-proto retransmits)? Recommended: yes, no new rule needed.

## Link peers

8. A link peer is one authenticated NodeId. It holds a `PeerAddr`, its paths (13-path-control.md), its candidates and `seq` guard (D63), and its hold count.
9. A `PeerAddr` is a virtual address in `240.0.0.0/4`, port 1 (01-transport.md, Paths rule 8). It is drawn only at rule 4 or a completed initiator handshake, never for an unauthenticated source. It is never reused: the next one counts up over the 2^28 addresses of the block.
10. At most `MAX_PEERS` = 4,096 live peers. A peer with no QUIC connection (`hold` count 0) for 120 s is removed. When the table is full, a new peer evicts the least recently active unheld one; with none, its `HELLO_DONE` is dropped.
11. A new handshake from a known NodeId updates that peer: same `PeerAddr`, the new path added. So a reconnect from a new port, a new network or a restart maps to the same peer, and QUIC never sees the change.
12. Re-handshake: the side that dialed (it holds the contact) runs a new handshake when every path to a held peer is dead, then every 1, 2, 4, 5 s until one completes, as `REGISTER` retries. The acceptor never dials back.
13. A direct path comes only from a completed handshake on that address, or from a signed candidate that answered a punch ping (13-path-control.md, rules 31–34). A relay path comes only from a handshake through that relay, or a `RECV` from a peer that already has a session.
14. Raw datagrams from an address that is no path of a peer are dropped, except `HELLO`, `HELLO_OK` and `HELLO_DONE` (rules 2–4) and punch `PEER_PONG`s (D63). A raw `HELLO` is answered only in direct-only mode, or from a candidate of a held peer (TBD 3).

## Dial flow

`LinkHandle::reach(contact, pin)` or `Transport::connect(NodeId)` for a known contact. Replaces specs/02-connectivity.md, rule 19a (D54 race).

1. Resolve `host` once, as before (rule 19a step 1).
2. Home relay: `host:port` is the own home relay. Run the handshake through the home registration.
3. Known relay: the host passes a pin for `host:port`. Register there (Relay rules 25–28) and run the handshake through `SEND`.
4. Otherwise classify `host:port` in one flight: an anonymous relay probe (Relay rule 29) and an anonymous `HELLO`. A relay answers only the probe with `COOKIE`; the node answers only the `HELLO` with a signed `HELLO_OK`. Neither carries the dialer's identity. A `COOKIE` continues at step 3 with its id; a `HELLO_OK` makes a direct session.
5. A link peer comes up on the first completed handshake. No QUIC packet goes out before: so there is never a second QUIC leg for one NodeId.
6. On a relay path, candidates and punching run at once (D63). `select` upgrades to a direct path and falls back to the relay.
7. Budget: `DIAL_BUDGET` = 5 s for the classification, the registration and the handshake. Failure codes: a relay id mismatch gives `relay.id_mismatch`; a `HELLO_OK` signed by another key gives `transport.identity_mismatch`; else `transport.unreachable`.
8. Pins: a relay id learned at step 4 is returned in `Reached` once the handshake through that relay completed (specs/02-connectivity.md, rule 21a). A direct session at `host:port` reports that a pin for it is wrong.

## Boundary

| `lattice-link` owns | Notes |
|---|---|
| `NetCore` with its tests (from `lattice-quic` `core::netcore`) | 10-netcore.md rules unchanged |
| Registrations, relay id pin checks, relay statuses, home relay | Pins stay kept by hosts (D54); passed per `reach` |
| Link handshake, peers, `PeerAddr`s (from `core/vaddr.rs`) | Rules 1–14 |
| Dial flow and classification probe (from `node/relay.rs`, `api/at.rs`) | The race in `api/race.rs` is deleted |
| Demux, `SEND`/`RECV` wrap, source admission (from `node/route.rs`, `known_source`) | 01-transport.md, Paths rule 10 |
| Paths, peer ping, `select`, candidates, punching (D58, D63) | 13-path-control.md |
| UDP socket shell, LAN addresses (`if-addrs`), `advertise_ip` | From `owner.rs`, `advertise.rs` |

| `lattice-quic` keeps | Notes |
|---|---|
| `Node`: quinn-proto endpoint, connections, streams, read credit, reuse (D4), drain | Remote address of every connection is a `PeerAddr` |
| Poke and warp (D61) | `poke` comes from the link's status |
| TLS 1.3 with raw public keys, the reset key, seeded CIDs | TLS NodeId must equal the link peer's NodeId, else close with `transport.identity_mismatch` |
| Owner loop, handles, `Pull` | It also polls the `LinkPort` (Owner model) |

## QUIC over link peers

15. Dial: `connect(NodeId)` asks the link for the peer (`reach`), then calls `Endpoint::connect` to its `PeerAddr` with TLS pinned to that NodeId.
16. Accept: the link delivers QUIC only from peers with a session, as from their `PeerAddr`. An Initial from one opens an inbound connection; `accept` yields the link's verified NodeId.
17. Every endpoint answer (stateless reset, refusal, version negotiation) goes to a `PeerAddr`, and `Node` hands it to `LinkCore::send`. So it reaches the peer on its current path. An answer to a removed peer is dropped.
18. A restarted node has no session for its old peers, so their QUIC is dropped until the dialer's re-handshake (rule 12). Then the old connection's next packet gets a stateless reset, through the link. Time: 2–3 s for the paths to die, plus about 2 RTTs.

## Link API

Sans-IO `LinkCore`, one caller: `Node`, in the owner task. Every call takes `&mut self`.

| Call | Meaning |
|---|---|
| `new(key, LinkConfig, nonces)` | Home relay or none, direct-only mode |
| `handle(now, wall, input) -> Option<Delivery>` | `Datagram{from, bytes}`, `Timer`, `NetworkChanged`, `SendFailed{to, kind}`. QUIC comes back as `Delivery{peer: PeerAddr, range}` |
| `send(now, peer, bytes) -> Option<Transmit>` | Wraps `bytes` on the peer's current path at once; `None` drops it |
| `poll_transmit(now) -> Option<Transmit>` | Registrations, keepalives, handshakes, pings, probes, candidates, punch pings |
| `poll_output() -> Option<LinkOutput>` | `Status{peer, status: LinkStatus, poke}`, `Reached{call, Result<Reached>}`, `Accepted{peer, node}`, `Relays(Vec<RelayStatus>)` |
| `command(now, call, LinkCmd)` | `Reach{contact, pin}`, `Cancel`, `SetHome`, `Probe` (relay test) |
| `hold(now, peer)`, `release(now, peer)` | A QUIC connection on `peer` is up or gone; registration uses follow (Connect sequence step 7) |
| `node_of(peer)`, `peer_of(node)`, `status(peer)` | Lookups; `status` seeds a new connection (12-node.md, rule 12) |
| `deadline()` | Earliest timer |

`LinkOutput` avoids the deck's `LinkEvent` (10-netcore.md › Link). `Status` reuses `lattice-transport`'s `LinkStatus`, so `Conn::status_changed` passes it up unchanged.

## Handle

`LinkHandle` (in `lattice-link`) serves the node's operator: `set_home`, the home and per-relay statuses, `reach(contact, pin) -> Reached{relay_id, kind}`, `local_addrs`, `advertise_ip`. Bins hold it: `latticed` and the deck keep pins and the relay config today.

Chosen over growing `Transport`: hosts need only `connect`, `accept` and `LinkStatus`. Relay config in the contract would put relays above L1 again. `Transport::network_changed` stays in the contract; the deck host calls it.

`LinkHandle` holds a bounded `mpsc::Sender<LinkCall>` and `watch` receivers. Its other ends, the `LinkPort`, go to the one owner task. `lattice_link::bind(cfg)` returns `(LinkParts, LinkHandle)`; `QuicTransport::start(parts, tls)` spawns the owner.

## Owner model

One owner task for both cores (D56): `Node` holds `LinkCore` as a field and polls the `LinkPort`. Two tasks over bounded `mpsc` were rejected:

1. A transmit is wrapped on the path the link holds when it is pulled (12-node.md, rule 10). A channel ages packets behind it.
2. Backpressure is the held datagram (12-node.md, rule 5). A channel buffers instead.
3. A poke and its warp act in the step of the `PEER_PONG` (S11, D61). A second task adds a hop and an order the harness cannot fix.
4. `hold`, `status` at a handshake and endpoint answers would become round trips with races.
5. The same inputs give the same outputs only with one order of events (12-node.md, invariant 14).

## Identity

| Key use | Crate | Context |
|---|---|---|
| Link handshake (`HELLO_OK`, `HELLO_DONE`) | `lattice-link` | `lattice/1 link hello ok`, `lattice/1 link hello done` |
| `CANDIDATES` (D63) | `lattice-link` | `lattice/1 candidates`; trusted under the session's NodeId |
| `REGISTER` | `lattice-link` through `RelayClient` | Relay rule 17 |
| TLS raw public key | `lattice-quic` | ALPN `lattice/1`; must equal the link NodeId |
| Stateless reset key | `lattice-quic` | `lattice/1 quic stateless reset` |

Both crates hold one immutable `Arc<NodeKey>`. The invite secret stays a pairing secret (specs/01-pairing.md); the link never sees it.

## Edges and budgets

| Step | `brickie` (`net` level unless named) | `deny.toml` wrappers |
|---|---|---|
| 1 | brick `link`; rules and links `link -> relay-proto`, `link -> transport`, `quic -> link`. `quic -> relay-proto` stays | `lattice-link`: `lattice-quic`. `lattice-relay-proto`: `lattice-quic`, `lattice-link`, `lattice-relay`. `lattice-link` joins `tokio` and `lattice-transport` |
| 4 | drop `quic -> relay-proto` (rule and link) | `lattice-relay-proto`: `lattice-link`, `lattice-relay` |
| 5 | export `link`; root links `latticed -> net/link`, `deck -> net/link`; `hosts -> net/link` `--scope test` (`deck-core` relay test) | `lattice-link`: `lattice-quic`, `latticed`, `lattice-deck` |

`quinn-proto` stays `lattice-quic` only, so the link can never reach QUIC. The link's `core` module imports no tokio, socket or clock (test `core_has_no_io_imports`), with the strict-tier lints. Budget: TBD 6.

## Harness

One shared fake pipe: `lattice-link` feature `harness` exports `harness::{Pipe, Relay}` (delays, drops, rewrites, send errors, in-process `RelayEngine`s). Only dev-dependencies turn it on: `lattice-link`'s own tests and `lattice-quic`'s. It adds no dependency, and its users reach it through the `quic -> link` edge.

| Tests | Crate |
|---|---|
| `NetCore` event sequences: S1–S3, S5–S7, S10, S12, ping and path rules | `lattice-link` |
| Handshake, peers, dial flow, punching, injected candidates, eviction | `lattice-link`, two `LinkCore`s on the `Pipe` |
| Two `Node`s on the `Pipe`: 12-node.md invariants, S4, S8, S9, S11, warp, restart reset | `lattice-quic` |

## Steps

Each step is one PR that builds, passes and keeps `brickie check` and `cargo deny check bans` green. New tests land first, RED (`#[ignore]` or a failing commit in the PR description, .rules/verification.md rule 4).

| # | PR | Content | Tests first |
|---|---|---|---|
| 0 | `docs` | This design, D64; fresh-context review | — |
| 1 | `refactor(link)` | Create `lattice-link`; move `NetCore`, `vaddr`, `Nonces`, `MAX_PEERS`, `same_endpoint` with their tests. `Node` calls them as before | Moved tests pass unchanged |
| 2 | `feat(relay)` | `HELLO`, `HELLO_OK`, `HELLO_DONE` in `PeerMsg`, signing and checks | Layout, roundtrip proptest, no amplification, decode fuzz seeds |
| 3 | `feat(link)` | Sessions in `LinkCore`: handshake, cookie, rate limit, peers, eviction, dial flow; `harness` feature; `lattice-quic` harness moves onto it | `a_forged_hello_ok_opens_nothing`, `a_replayed_hello_done_from_another_source_opens_nothing`, `no_peer_addr_before_authentication`, `a_full_table_evicts_an_unheld_peer`, `a_new_port_maps_to_the_same_peer`, `a_relay_contact_is_reached_relay_first`, `a_direct_contact_is_reached_with_a_signed_hello` |
| 4 | `feat(quic)!` | QUIC only over link peers; endpoint answers through `LinkCore::send`; the race, `Probe`, `DialRelay`, `ProbeAnswer` leave `lattice-quic`; `QuicTransport::reach` replaces `dial_at` for this step; specs/02 rule 19a and the dial tests change | `an_unauthenticated_initial_opens_no_connection`, `a_stateless_reset_reaches_a_relay_peer`, `a_restarted_node_resets_the_old_connection` (rule 18 timing), `a_tls_key_other_than_the_link_peer_closes` |
| 5 | `feat(link)` | `LinkHandle`, `LinkPort`; bins move off `HomeRelayHandle`, `relay_statuses`, `add_peer_relay`, `advertise_ip`, `QuicTransport::reach`; relay types move (TBD 4) | Bins' pin and relay tests through the handle |
| 6 | `refactor(link)` | Socket shell and LAN list into `lattice-link`; budget set | Owner tests |
| 7+ | `feat(link)` | M2.5 per D63, only in `lattice-link`: path list, `select`, signed `CANDIDATES` under the session's NodeId, punch rounds | 13-path-control.md › Test plan, S9 |

Step 3 adds code whose production caller lands in step 4; its tests are its callers. Steps 3 and 4 may ship as one PR if review prefers.

## Open questions

1. TBD: classification of a contact (Dial flow step 4). Options: (a) one flight of an anonymous probe and an anonymous `HELLO`, as above; (b) mark a direct contact in the address (changes D54 and invites); (c) relay first, then a direct `HELLO` after the budget (5 s for every relay-`none` worker). Recommended: (a): no QUIC leg, no identity leaked, one RTT.
2. TBD: re-handshake on path death costs 2–3 s after a restart (rule 18). Should a node answer QUIC from a source with no session by a signed `NO_SESSION`, rate-limited and no bigger than the packet? Recommended: not now; measure first.
3. TBD: should a relay-mode node answer a raw `HELLO` from any source (direct reach on a LAN), or only in direct-only mode and from candidates? Recommended: only as rule 14 says; it keeps today's exposure.
4. TBD: move `HomeRelay`, `RelayStatus`, `Registration`, `RelayError` from `lattice-transport` to `lattice-link` in step 5? Only bins and one `deck-core` test use them. Recommended: yes.
5. ~~TBD: trust `CANDIDATES` after a TLS callback?~~ Resolved: the link's own handshake authenticates the NodeId; no TLS callback.
6. TBD: `lattice-link` budget. Options: (a) size after step 6 plus 15%; (b) plus the M2.5 growth, signed off once. Recommended: (b), about 3,500 lines, re-measured after M2.5.
7. TBD: link-level allowlist (drop a `HELLO_DONE` from an unpaired NodeId before a `PeerAddr`)? Pairing needs unknown NodeIds, so hosts authorize after `accept` as today. Recommended: no.
