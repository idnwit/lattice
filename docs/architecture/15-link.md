# 15 — Link: authenticated peer connectivity under QUIC (L1)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft (D64, proposed). All numbers are proposed.
Owns: the boundary between `lattice-link` and `lattice-quic`, the link API and handle, QUIC over link peers, the owner model, edges, the shared harness, the delivery steps. Handshake, peers and dial flow: [16-link-handshake.md](16-link-handshake.md). NetCore: [10-netcore.md](10-netcore.md). `Node`: [12-node.md](12-node.md). Paths and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

`lattice-link` creates and authenticates peer connections itself: a Noise_IK handshake framed as WireGuard's proves both NodeIds, and `accept` yields a verified NodeId.
It dials relay first, then punches to direct (D63), and falls back to the relay. A contact with no relay is reached directly, with the same handshake.
Its API is datagram-level and path-agnostic: send and receive by link peer, path status per peer, and a handle for the node's relay config.
`lattice-quic` opens QUIC only over a link peer, multiplexes streams and keeps TLS as a second layer. It names no relay, probe or path.
One owner task runs both cores (D56). The D54 dial race goes. This is a behavior change, delivered as feature PRs with tests first.

## Layers

```
hosts ───────────► lattice-transport  Transport / Conn: connect(NodeId), accept, LinkStatus
                         ▲ implements
bins ──► lattice-quic    quinn-proto over link peers: connections, streams, TLS, reset key
   │                     │ PeerAddr, bytes, LinkStatus
   └───► lattice-link    handshake, relays, pings, paths, select, candidates, punching
                         │ datagrams
         lattice-relay-proto  relay wire, RelayClient, PeerMsg (sans-IO)
```

`lattice-link` runs its handshakes and sessions on `lattice-link-session`, a sans-IO leaf of `net` that only it uses (open question 11): the `CryptoResolver` on `snow`, `INIT` and `RESP` with their macs, cookies, the handshake budget and its shares, sessions and their replay window. Peers, dial, relays and the harness stay in `lattice-link`.

Bins wire both adapters from step 5: `lattice-link` for the node's relay config and contacts, `lattice-quic` for the `Transport`. Hosts see only `lattice-transport`.

## Boundary

| `lattice-link` owns | From |
|---|---|
| `NetCore` with its tests, steps 1–5; deleted in step 6, `LinkCore` holds its rules | `lattice-quic` `core::netcore` |
| Registrations, relay statuses, the home relay | `netcore/relays.rs`, `api.rs` (`HomeRelayHandle`, `relay_statuses`) |
| Handshake, sessions, cookies, link peers, `PeerAddr`s (16-link-handshake.md); the session crypto in `lattice-link-session` | `core/vaddr.rs`, new |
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
| TLS 1.3 with raw public keys, the reset key, keyed CIDs (12-node.md, rule 24) | TLS NodeId must equal the link peer's NodeId |
| Owner loop, handles, `Pull` | It also drains the `LinkPort` |
| `QuicTransport::start(parts)` | Takes the key and socket from `LinkParts` |

## QUIC over link peers

15. Dial: `connect(NodeId)` asks the link for a session (rule 19), then calls `Endpoint::connect` to the peer's `PeerAddr` with TLS pinned to that NodeId. The Initial goes right behind `CONFIRM` (16-link-handshake.md, rule 20).
16. Accept: the link delivers QUIC only from paths of peers with a session, as from their `PeerAddr`. An Initial from one opens an inbound connection. `accept` yields the link's NodeId; a TLS key for another NodeId closes the connection with `transport.identity_mismatch`.
17. Every endpoint answer (stateless reset, refusal, version negotiation) goes to a `PeerAddr`. `Node` hands it to `LinkCore::send`, which sends it on the peer's current path. An answer to a removed peer is dropped.
18. A restart of either side resets the old connection within `TICK` plus 3 RTTs after the restarted node's `REG_OK` (16-link-handshake.md, rule 52).
19. `connect(NodeId)` uses the peer's session when one exists (a dialed or accepted peer), after its registration holds a token (16-link-handshake.md, rule 47). Else it fails at once with `transport.unreachable`: a host that wants a new session calls `LinkHandle::reach(contact, pin)` first, with the pin it owns. The link keeps no contact or pin past the call; hosts own and store both (D54).

## Link API

Sans-IO `LinkCore`, one caller: `Node`, in the owner task. Every call takes `&mut self`.

| Call | Meaning |
|---|---|
| `new(key, LinkConfig, seeds) -> Result<LinkCore, LinkError>` | Home relay or none, direct-only mode; in tests, seeds for nonces, ephemerals, indexes and cookie secrets. Fails `link.entropy` when the OS gives no randomness for the boot id (16-link-handshake.md, rule 7) |
| `handle(now, wall, input) -> Option<Delivery>` | `Datagram{from, bytes}`, `Timer`, `NetworkChanged`, `SendFailed{to, kind}`. QUIC comes back as `Delivery{peer: PeerAddr, range}` |
| `send(now, peer, bytes) -> Option<Transmit>` | Wraps `bytes` on the peer's current path at once; `None` drops it |
| `poll_transmit(now) -> Option<Transmit>` | Registrations, keepalives, handshakes, cookie replies, `UNKNOWN_INDEX`, session records (pings, candidates, punch pings) |
| `poll_output() -> Option<LinkOutput>` | `Status{peer, status: LinkStatus, poke}`, `Session{call, Result<PeerAddr>}`, `Reply{call, LinkReply}`, `Relays(Vec<RelayStatus>)` |
| `session(now, call, node)` | A session for `node` (rule 19); answered by `Session` |
| `command(now, call, LinkCall)` | An opaque `LinkHandle` request; answered by `Reply` |
| `hold(now, peer)`, `release(now, peer)` | A QUIC connection on `peer` is up or gone (16-link-handshake.md, rule 33) |
| `node_of(peer)`, `status(peer)`, `deadline()` | Lookups; `status` seeds a new connection (12-node.md, rule 12) |

`Node` passes every `LinkCall` to `command` and every `LinkReply` back to its oneshot unread: it never matches on `Reach` or `SetHome`. `LinkOutput` avoids the deck's `LinkEvent` (10-netcore.md › Link). `Status` reuses `LinkStatus`, so `Conn::status_changed` passes it up unchanged.

## Handle

`LinkHandle` (in `lattice-link`) serves the node's operator: `set_home`, `clear_home`, `test_home`, `set_direct`, the home and per-relay statuses, `reach(node, addr) -> Reached{peer, kind}`, `trust(Vec<NodeId>)`, `local_addr`, `advertise_ip`. Bins hold it: `latticed` and the deck keep the relay config.

`trust` replaces the trusted set (16-link-handshake.md, rules 11, 14, 32). Over `MAX_TRUSTED` = 256 NodeIds it fails and keeps the previous set; it never truncates, so which peers are trusted never depends on list order. Bins push the host's full paired list, `worker/decks` in `latticed` and `deck/workers` in the deck, at start and on every change of that list; hosts never reach `lattice-link` (.rules/architecture.md). Check: `trust_replaces_the_trusted_set` (`lattice-link`), `the_trusted_set_follows_the_paired_decks` (`latticed`), `the_trusted_set_follows_the_paired_workers` (deck).

Deck controls (specs/features/settings.md, rules 29a, 30, 30a; specs/core/01-connectivity.md, rules 20a, 25–28; proposed):

- `set_home(relay)` and `clear_home()` change the home relay live, between `none` and a relay too. `clear_home` ends the home registration. While a dial or a peer path uses it, it stays as an extra registration (16-link-handshake.md, rule 47) until unused. Both return once the statuses show the change (12-node.md, rule 19); `false` when the node is gone.
- `home()` is a `watch::Receiver<Option<RelayStatus>>` on every node: `None` while there is no home relay. So a node bound without a relay can `set_home` later, and its host watches the same receiver. It moves only when the home status did (12-node.md, rule 19). `relay_statuses()` lists the home relay first when there is one; `RelayStatus::is_home` marks it.
- `RelayStatus::rtt()` is the latest relay RTT sample (01-transport.md, Relay rule 30). `RelayStatus::last_ack()` is when the last `PONG` or accepted `REG_OK` came, in the link's monotonic clock. Only another `last_ack` of the same node compares with it. Each `PONG` and `REG_OK` changes it, so the home watch moves on each. The deck stamps its own clock at each change and shows the age as `Last keepalive`.
- `test_home() -> Result<Duration, RelayTestError>` runs `Test relay` (specs/core/01-connectivity.md, rule 28): a `KEEPALIVE` to the home relay at once, or a `REGISTER` when unregistered. It answers the time from the call to the home relay's next `PONG` or `REG_OK`; an answer to an older `KEEPALIVE` counts too. The core's timer fails it with `relay.timeout` after `RELAY_TEST_TIMEOUT` = 5 s. No home relay fails at once with `link.no_home`; a gone node, with `transport.closed`.
- `set_direct(Direct)` turns direct paths on or off live; `LinkConfig::with_direct` sets it at bind. Default `Direct::On`. Behavior: 13-path-control.md, rule 37.

Check: `a_keepalive_pong_gives_the_relay_rtt`, `a_late_pong_gives_no_rtt_sample`, `a_second_pong_keeps_the_sample`, `an_accepted_reg_ok_is_the_last_answer`, `keepalive_now_sends_at_once_and_keeps_the_schedule` (`lattice-relay-proto` client); `a_cleared_home_ends_its_registration`, `a_cleared_home_used_by_a_peer_stays_an_extra`, `a_direct_only_node_can_set_a_home_later`, `a_keepalive_pong_gives_the_relay_rtt`, `each_pong_moves_last_ack`, `test_home_answers_the_pong_rtt`, `test_home_registers_when_unregistered`, `test_home_times_out_on_the_core_timer`, `test_home_without_a_home_fails_at_once`, `test_home_on_a_stopped_registration_fails_at_once`, `relay_test_error_codes_are_stable_and_namespaced` (`lattice-link` core); `the_home_watch_exists_without_a_relay`, `test_home_reaches_the_port`, `set_direct_reaches_the_port` (`lattice-link` handle). `direct` off: 13-path-control.md › Test plan, rule 37.

Chosen over growing `Transport`: hosts need only `connect`, `accept` and `LinkStatus`, and relay config in the contract would put relays above L1 again. `Transport::network_changed` stays in the contract; the deck host calls it.

`LinkHandle` holds a bounded `mpsc::Sender<LinkCall>` with a oneshot per call, and `watch` receivers. The other ends, the `LinkPort`, go to the one owner task. `lattice_link::bind(LinkConfig)` binds the socket and returns `(LinkParts, LinkHandle)`. `QuicTransport::start(parts)` spawns the owner.

Since step 6 every `PortCall` carries one `LinkCall` (`Reach`, `SetHome`, `Trust`, `TestHome`, `SetDirect`), which `Node` passes to `LinkCore::command`. Relay status watches sit on the `LinkPort`: the owner publishes `LinkCore`'s statuses there, and the home watch moves only on a change (each `PONG` is one: `last_ack`). Steps 4 and 5 sent `SetHome` to `NetCore`; step 6 deleted `NetCore`. Config errors keep their kind with a link code: `link.non_loopback_bind` (was `quic.non_loopback_bind`).

## Owner model

One owner task for both cores (D56): `Node` holds `LinkCore` as a field and drains the `LinkPort`. Two tasks over bounded `mpsc` were rejected:

1. A transmit is wrapped on the path the link holds when it is pulled (12-node.md, rule 10). A channel ages packets behind it.
2. Backpressure is the held datagram (12-node.md, rule 5). A channel buffers instead.
3. A poke and its warp act in the step of the `PEER_PONG` (S11, D61). A second task adds a hop and an order the harness cannot fix.
4. `hold`, `status` at a handshake and endpoint answers would become round trips with races.
5. The same inputs give the same outputs only with one order of events (12-node.md, invariant 14).

## Identity

| Key use | Crate | How |
|---|---|---|
| Link handshake and sessions | `lattice-link` | X25519 image of the node key (16-link-handshake.md, rules 1–6); no signature |
| `CANDIDATES`, pings (D58, D63) | `lattice-link` | Session AEAD records; no signature |
| `REGISTER` | `lattice-link` through `RelayClient` | ed25519 signature (Relay rule 17) |
| TLS raw public key | `lattice-quic` | ALPN `lattice/1`; must equal the link NodeId |
| Stateless reset key | `lattice-quic` | `lattice/1 quic stateless reset` |

Both crates hold one immutable `Arc<NodeKey>`. The invite secret stays a pairing secret (specs/core/01-connectivity.md); the link never sees it.

## Crypto crate

Compared for the Noise_IK state machine:

| | `snow` | Own Noise_IK on `curve25519-dalek`, `chacha20poly1305`, `blake2` |
|---|---|---|
| License | Apache-2.0 or MIT | BSD-3-Clause; Apache-2.0 or MIT |
| Fit | Sans-IO: byte buffers in and out; `no_std` with `alloc`; pluggable `CryptoResolver` | Sans-IO by construction |
| Correctness | Generic Noise, tested against the Noise test vectors | About 300 lines of our own handshake code to prove |
| Audit | One: Trail of Bits, 2024, for AgileBits (linked from the `snow` README as "a few minor issues") | Not checked: `snow` passed |
| Maintenance | Checked at step 3 (2026-12-03): 0.10.0 on 2025-07-19, 0.10.1 to 0.10.3 and 0.9.7 on 2026-11-30 and 2026-12-01; the repository is not archived | RustCrypto and dalek, widely used |
| Advisories | RustSec: RUSTSEC-2024-0011 (fixed in 0.9.5) and RUSTSEC-2026-0626 (handshake rollback kept the cipher state; fixed in 0.10.2 and 0.9.7). Pinned `>= 0.10.3`. The link drops a `HandshakeState` after any error, so it never reuses a rolled-back one | — |

Chosen: `snow` for the handshake, built without its default resolver. A `CryptoResolver` of our own gives it only what `Noise_IK_25519_ChaChaPoly_BLAKE2s` needs: X25519 on `curve25519-dalek` (already in the tree through `ed25519-dalek`; with the contributory check of 16-link-handshake.md, rule 5), `chacha20poly1305` and `blake2`. Its `Random` draws from the OS in production and from a seed in tests, so ephemerals and indexes are deterministic in the harness (.rules/verification.md, rule 2). So `aes-gcm`, `sha2` and `x25519-dalek`, which the default resolver pulls in, stay out. The same `blake2` and `chacha20poly1305` give WireGuard's `mac1`, `mac2`, cookie (`XChaCha20Poly1305`) and the `DATA` records, which Noise does not define. The resolver, the handshake messages, cookies, the handshake budget and sessions live in `lattice-link-session` (open question 11), the only user of `snow` and `chacha20poly1305`; `lattice-link` names `snow` only through its re-exported `HandshakeState`.

`boringtun`'s WireGuard was rejected: it is tied to IP tunnels and its own key types. The step-3 check passed (open question 8), so the fallback, our own Noise_IK on the same primitives, is not built. Our resolver is checked against the cacophony vector for `Noise_IK_25519_ChaChaPoly_BLAKE2s` that `snow` ships.

## Connection layer (D66)

Status: proposed. Crate `lattice-conn`, between the handler and `lattice-quic`.

| Layer | Crate | Role |
|---|---|---|
| Handler | per feature (pairing, sync, apps) | Takes a connection. Names no relay, path or key |
| Connection | `lattice-conn` (new) | `connect(target, identity) -> Connection`. Signs requests with the key the identity holds. Uses the link's punch by setting |
| QUIC | `lattice-quic` | QUIC over a link peer. Unchanged |
| Link | `lattice-link` | Noise_IK link peer; relay first, then direct by punch (D63). Unchanged; the dial race stays out of this layer |

Rules (proposed):
1. `target` is a `Contact` (01-pairing.md › Contact). It names the worker NodeId, which TLS and the link handshake pin.
2. `identity` is one of two forms. `Pair{pair_id, pair_key}`: the one-time pair-key of connect info, used only to pair. `Deck{deck_id, deck_key}`: the deck's private key, used for every later connect. `pair_id` is a UUID (16 random bytes). `deck_id` is a function of the deck's public key: the NodeId itself.
3. The library picks the scheme from the key the sender proves with. Under `Pair`, a MAC: BLAKE3 keyed hash under the pair-key over a context string, then the length-prefixed fields of the request. Under `Deck`, an ed25519 signature by the deck private key. The pair-key is random and derives from nothing. The receiver reads `pair_id` or `deck_id` first, loads the record that names (the open pairing, or the allowlist entry), and checks the signature against it. A check compares in constant time.
4. A pairing is a `connect` with a `Pair` identity: the one request is `PairRequest{pair_id, deck_id, name, mac}`. A paired connect is a `connect` with a `Deck` identity. There is no third form, and no secret travels as such.
5. The punch to direct is automatic: `lattice.connectivity.direct` (10-settings.md) decides it. The connection layer adds no option and no punching code.
6. A `pair_id` or `deck_id` that the receiver does not know is refused as `transport.refused`, with nothing written.
7. The deck signs no worker reply. The worker's identity is pinned by the link and TLS to the NodeId in the contact.
8. Scope of the first version: the library exposes `Identity`, the `mac`/ed25519 sign and verify of a request (`Signer`, `verify_pair`, `verify_deck`) and `connect`. A paired connect is authenticated by the deck key in the link handshake and TLS; per-message signing of sync traffic is TBD.

## Edges

| Step | `brickie` (`net` level unless named) | `deny.toml` |
|---|---|---|
| 1 (done on branch `feat/link-step1`) | brick `link`; rules and links `link -> relay-proto`, `link -> transport`, `quic -> link`. `quic -> relay-proto` stays | `lattice-link`: wrappers `lattice-quic`. `lattice-relay-proto`: add `lattice-link`. `lattice-transport`: add `lattice-link` |
| 2 (done on branch `feat/link-step2`) | — | `blake2`: wrappers `lattice-key` (its first user); `lattice-relay-proto` takes no crypto crate |
| 3 | brick `link-session`; rules and links `link-session -> relay-proto`, `link -> link-session` (uses, and reexports for `Entropy`) | `lattice-link-session`: wrappers `lattice-link`. `lattice-relay-proto`: add `lattice-link-session`. New bans, written from the step-3 `cargo tree` and kept in step with it: `snow` and `chacha20poly1305` wrappers `lattice-link-session`; `blake2` adds `lattice-link-session`. `snow` without its default resolver uses neither. `aes-gcm` and `x25519-dalek` must not appear: a ban with no wrapper checks it. `sha2` keeps the users the tree had before the link (`ed25519-dalek`, `cranelift-codegen`, `nsh-core`, `nsh-updater`; the NSH crates are historical, D67); the link adds none |
| 4 (done on branch `feat/link-step4`) | — | `tokio`: add `lattice-link` (its first tokio code, the socket shell) |
| 5 (done on branch `feat/link-step5`) | export `link`; root links `latticed -> net/link`, `deck -> net/link`; `hosts -> net/link` `--scope test` (`deck-core` relay and restart tests). `Node` builds its `LinkCore` with `LinkCore::with_os` or `with_seed`, so `quic` names no `link-session` item | `lattice-link`: add `latticed`, `lattice-deck` |
| 6 (done on branch `feat/link-step6`) | `quic -> relay-proto`: rule and link go, test scope included. `lattice-quic`'s node tests that build relay frames get them from `lattice-link`'s `harness` feature | `lattice-relay-proto`: wrappers `lattice-link`, `lattice-relay` |

`quinn-proto` stays `lattice-quic` only, so the link never reaches QUIC. The link's `core` module imports no tokio, socket or clock (test `core_has_no_io_imports`) and takes the strict-tier lints. Step 1 moved the code unchanged, so it does not deny them: `peer.rs` divides `TICK` and the moved tests use plain arithmetic. Decided by the owner: from step 3, new link code takes the strict tier, and moved step-1 code stays untouched. Each new module root (`core/link.rs`, `harness.rs`) carries `#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]`; `core/netcore` and `core/vaddr` kept the base set until step 6 deleted them. `lattice-link-session` takes the strict tier crate-wide and has its own no-I/O test (`crate_has_no_io_imports`). Budget: 1,350 lines at step 1; 4,000 lines from step 2 (owner sign-off; open question 6); from step 3, 6,000 lines through M2.5, re-measured after M2.5 (owner sign-off; open question 11). `lattice-link-session`: 1,350 lines, its size at the split plus about 15%. Both in `scripts/check-budgets.sh` and the Budgets rows of .rules/architecture.md.

## Harness

One shared test support: `lattice-link` feature `harness`, enabled only by dev-dependencies. Step 1 put `NetCore`'s test views there for `lattice-quic`'s two-`Node` tests; step 6 deleted them with `NetCore`. It adds no dependency and is reached through the edges above.

- `harness::Pipe`: the fake datagram pipe with in-process `RelayEngine`s (delays, drops, rewrites, send errors), sans-IO. From step 3.
- `harness::UdpRelay`: a tokio UDP loop around `RelayEngine`, for real-socket tests. From step 6; it replaces the loops in `lattice-quic` `tests/support/mod.rs` and `tests/relay_connect.rs`.
- `harness::frames`: reads relay frames (`inner`, `is_send`) for `lattice-quic`'s node tests. From step 6, so `lattice-quic` needs no `lattice-relay-proto` even in tests.
- `harness::MemRelay`: one in-process `RelayEngine` with its address and id, for `lattice-quic`'s two-`Node` harness. From step 6.

| Tests | Crate |
|---|---|
| Registrations, pings and relay statuses on `LinkCore` (13-path-control.md rules 7–19). The recovery scenarios S1, S2, S3, S5, S6, S7, S10 and S12, the wake on any input, and the determinism proptest, ported from `NetCore` in step 6 (`tests_scenarios`). S9 waits for step 7 | `lattice-link` |
| Handshake, cookies, sessions, peers, admission, dial flow, punching (16-link-handshake.md › Invariants) | `lattice-link`, two `LinkCore`s on the `Pipe` |
| Resolver vector, handshake messages, cookies, the handshake budget, replay window | `lattice-link-session` |
| Two `Node`s on the `Pipe`: 12-node.md invariants, S4, S8, S9, S11, warp, restarts | `lattice-quic` |
| Real UDP: direct and relay connect, dial flow end to end | `lattice-quic` `tests/`, `lattice-deck-core` `tests/` on `UdpRelay` |

## Steps

Each step is one PR that builds, passes, and keeps `brickie check` and `cargo deny check bans` green. Its new tests land first, RED (.rules/verification.md, rule 4). No step uses an item a later step adds.

| # | PR | Content | Tests first |
|---|---|---|---|
| 0 | `docs` | D64, 15 and 16; fresh-context review | — |
| 1 | `refactor(link)` | Done on branch `feat/link-step1`: `lattice-link` with `NetCore`, `vaddr`, `Nonces`, `MAX_PEERS`, `same_endpoint`, the `harness` feature, the 1,350-line budget | Moved tests pass unchanged |
| 2 | `feat(relay)` | Done on branch `feat/link-step2`. Codecs of `INIT`, `RESP`, `COOKIE_REPLY`, `DATA`, `UNKNOWN_INDEX` and the inner records in `lattice-relay-proto` (framing only, no crypto; `tag` is 8 opaque bytes); `lattice-key` gains the X25519 conversions with the alias checks, and `tag_key` and `tag` on `blake2` (16-link-handshake.md, rules 6, 11). The `lattice-link` budget goes to 4,000 lines in `scripts/check-budgets.sh` and .rules/architecture.md | Layouts, sizes, roundtrip proptest, decode fuzz seeds, conversion known-answer tests against libsodium's vectors, `tag` known-answer vectors (16-link-handshake.md, rules 2, 11) |
| 3 | `feat(link)` | Done on branch `feat/link-step3`. Needs step 2's budget; the session crypto split into `lattice-link-session` and the budgets of open question 11. Sessions in `LinkCore` on `snow` with our `CryptoResolver`: handshake, `mac1`, `mac2`, cookies, budgets, replay, records, peers, holds, eviction, `UNKNOWN_INDEX`, dial flow, contacts; `harness::Pipe`. Inert in production until step 6: `Node` never routes a datagram to it, and `NetCore` drops `0x33`–`0x37` as unknown peer control while the race still runs | 16-link-handshake.md invariants 1–11, 14 (link part), 17–19 |
| 4 | `refactor(link)` | Done on branch `feat/link-step4`. Socket shell (`LinkSocket`: bind, receive, send error kinds) into `lattice-link`, in its `socket` module outside `core`; the owner loop uses it. The LAN list (12-node.md, rule 19a) was never built, so nothing moved: it lands in `lattice-link` with M2.5 | Owner tests unchanged |
| 5 | `feat(link)` | Done on branch `feat/link-step5`. `LinkHandle`, `LinkPort`, `LinkConfig`, `lattice_link::bind`, `QuicTransport::start`. Callers move off `QuicConfig`, `HomeRelayHandle`, `relay_statuses`, `add_peer_relay`, `advertise_ip`, `local_addr`: `bins/latticed`, `bins/deck`, `crates/hosts/deck-core/tests/relay.rs`, `tests/restart.rs` (`QuicConfig::direct`), `tests/e2e`. Relay types move (open question 4). `LinkHandle::trust` wired in both bins. Behavior unchanged: the race still runs through `QuicTransport::dial_at`. `add_peer_relay` is deleted, not moved: only `lattice-quic`'s own tests called it, and they now pin the relay through `dial_at`. `tests/e2e` needed no change | Bins' relay and pin tests through the handle; `trust_replaces_the_trusted_set`, `the_trusted_set_follows_the_paired_decks`, `the_trusted_set_follows_the_paired_workers` |
| 6 | `feat(quic)!` | Done on branch `feat/link-step6`. QUIC only over link peers (rules 15–19); endpoint answers through `LinkCore::send`; pings move into session records. Deleted from `lattice-quic`: the race, `Probe`, `DialRelay`, `ProbeAnswer`, `dial_at`, `Dialed`, `DIAL_BUDGET`, `add_peer`. Callers move to `LinkHandle::reach` and `Transport::connect`: `bins/latticed/src/pair.rs`, `bins/deck/src/net.rs`, `crates/hosts/deck-core/tests/relay.rs`, `crates/hosts/deck-core/tests/restart.rs` (`add_peer`). `harness::UdpRelay` and `harness::frames` replace `lattice-quic`'s relay loops and frame helpers. Spec rule 19b takes effect. Also deleted: `NetCore`, `vaddr` and their tests. Production connection IDs are keyed from the node key, so a restart resets (12-node.md, rule 24) | `an_unauthenticated_initial_opens_no_connection`, `a_stateless_reset_reaches_a_relay_peer`, 16-link-handshake.md invariants 12–14, 16, `a_tls_key_other_than_the_link_peer_closes`; `latticed`'s `the_pin_follows_the_host_until_a_direct_win` on `reach`; dial rule tests replaced by the dial flow tests |
| 7 | `feat(link)` | Done on branch `feat/link-step7`. M2.5 per D63 as amended, only in `lattice-link`: per peer a path list and `current`, `select` and the better count each tick, failover in the same tick, dead direct paths that are not current removed; `CANDIDATES` and `CANDIDATES_ACK` records (announce on the first connection and on each `REG_OK`, the 5 s change limit, 6 resends); punch rounds for connected peers (one per 30 s, stopped with the last connection); the punch `PONG` and rule 37's `PING` back (exact `t`, at most 4 waiting per peer) make direct paths, at most 3 per peer, never pushing out a relay path; rule 40 admits a candidate's `INIT` through an index by address; an `UNKNOWN_INDEX` moves no path, and our re-handshake that confirms only through the relay leaves the direct path (rule 23); a handshake from a new direct address becomes current only on the sealed `PONG` to our `PING` there (rule 37). QUIC keeps one `PeerAddr` and never learns the path. LAN candidates from `if-addrs` in the socket shell (`Lan` in `LinkParts`; the QUIC owner lists at start and on each network change). `SignedCandidates` and the signed `0x32` form are deleted. `harness::Nat` simulates port-preserving and per-destination NATs in `Pipe` and in `lattice-quic`'s two-`Node` harness | 13-path-control.md › Test plan, S9; 16-link-handshake.md invariants 10 and 15 |

Step 3 adds code whose production caller lands in step 6; its tests are its callers.

## Open questions

1. ~~TBD: how the dialer learns what answers at a contact's `host:port`.~~ Resolved by the owner: one flight of an anonymous probe and an `INIT` (16-link-handshake.md, rule 43).
2. ~~TBD: `NO_SESSION`?~~ Resolved: replaced by `UNKNOWN_INDEX`, which only starts a handshake (16-link-handshake.md, rule 23).
3. ~~TBD: should a relay-mode node answer a raw `INIT` from any source (direct reach on a LAN)?~~ Decided by the owner: no. 16-link-handshake.md, rule 40 keeps today's exposure, and a punched path recovers through the relay (rule 23).
4. ~~TBD: move `HomeRelay`, `RelayStatus`, `Registration`, `RelayError` from `lattice-transport` to `lattice-link` in step 5?~~ Decided by the owner: yes, in step 5. Only bins and `deck-core` tests use them.
5. ~~TBD: trust `CANDIDATES` after a TLS callback?~~ Resolved: `CANDIDATES` is a session record (D63 amended).
6. ~~TBD: `lattice-link` budget.~~ Decided by the owner: 4,000 lines, tests excluded, covering D64 steps 2–6 and M2.5; re-measured after M2.5 and lowered if well under. The script change lands with step 2.
7. ~~TBD: link-level allowlist before a `PeerAddr`?~~ Decided by the owner: no. Pairing needs unknown NodeIds; hosts authorize after `accept`, and the peer bounds cap the cost.
8. ~~TBD: `snow`'s audit and maintenance status, checked at step 3.~~ Decided by the owner: `snow` unless the check fails. The check passed (§ Crypto crate): maintained, one third-party audit, both RustSec advisories fixed in the pinned `>= 0.10.3`.
9. ~~TBD: keep `transport.identity_mismatch` only for TLS?~~ Decided by the owner: yes. A key other than the contact's at `host:port` fails `mac1` there, so the dialer sees no answer, and the dial ends `transport.unreachable`. TLS still reports `transport.identity_mismatch` past the link.
10. TBD: `REKEY_AFTER`, `REJECT_AFTER`, `HANDSHAKES`, its shares and the peer bounds are WireGuard's values or proposed; measure on a deck.
11. ~~TBD: the `lattice-link` budget after step 3.~~ Decided by the owner: split and raise. Step 3 measured 4,815 lines against 4,000. The session crypto (resolver, handshake messages, cookies, handshake budget, sessions, replay window) moves to the new leaf `lattice-link-session`, budget 1,350 (1,149 at the split plus about 15%). `lattice-link` goes to 6,000 lines through M2.5 (3,714 after the split), re-measured after M2.5.
