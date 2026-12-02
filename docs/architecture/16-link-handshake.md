# 16 — Link handshake, link peers and the dial flow (L1)

Status: draft (D64, proposed). All numbers are proposed.
Owns: the link handshake wire and rules, link peers and their `PeerAddr`s, admission of raw datagrams, `NO_SESSION` and re-handshakes, the dial flow and its budget. Crate boundary and API: [15-link.md](15-link.md). Paths and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

Two nodes prove their NodeIds to each other before any QUIC packet: three signed peer control messages, raw on a direct path or inside `SEND`/`RECV`.
The responder keeps no state and signs nothing for a source that has not proven it can receive, once it is under load.
A link peer and its `PeerAddr` exist only after a completed handshake. A known NodeId keeps its peer across new ports, networks and restarts.
A node that gets traffic it has no session for says so with `NO_SESSION`, and the other side re-handshakes at once.

## Wire

Peer control range `0x30`–`0x3F` (01-transport.md › Relay wire format). The relay binary does not change: it forwards `SEND` payloads unread and drops raw `0x30`–`0x3F` (Relay rule 5).

```
HELLO        [0x33][dst node_id 32][nonce 16][cookie 16][pad 64]                     129 bytes
HELLO_RETRY  [0x36][nonce 16][cookie 16]                                             33 bytes
HELLO_OK     [0x34][src node_id 32][nonce 16][cookie 16][sig 64]                     129 bytes
HELLO_DONE   [0x35][src node_id 32][dst node_id 32][nonce 16][cookie 16][sig 64]     161 bytes
NO_SESSION   [0x37]                                                                  1 byte
sig (HELLO_OK)   = ed25519(responder key,  "lattice/1 link hello ok"   || src || nonce || cookie)
sig (HELLO_DONE) = ed25519(initiator key,  "lattice/1 link hello done" || dst || nonce || cookie)
cookie           = first 16 bytes of blake3::keyed_hash(secret, bucket || source || nonce)
```

`pad` and an all-zero `cookie` in a first `HELLO` are zero bytes. `bucket` = `unix_secs / 30` of the responder's wall clock, 8 bytes big-endian. `source` is the datagram's `ip:port` in v4-mapped form (18 bytes), or on a relay path the relay's `ip:port` and the `RECV` `src` (50 bytes). `secret` is 32 random bytes drawn at process start, never stored. A restart voids every cookie; the initiator's retransmits recover.

## Handshake

1. The initiator sends `HELLO` with `dst` = the NodeId it means, a fresh random `nonce` and an all-zero `cookie`. It names no initiator and has no signature.
2. The responder drops a `HELLO` whose `dst` is not its own NodeId. It answers on the path the `HELLO` came by.
3. Signing budget: the responder signs at most `HELLO_SIGNS` = 64 `HELLO_OK` per second node-wide, and at most 10 per second per source, burst 20. Sources are IPv4 addresses, IPv6 /48s, or the `src` of a relay path. At most 4,096 sources are tracked, least recently used evicted. A relay registration gets at most half of `HELLO_SIGNS`.
4. Under the budget, a `HELLO` gets a `HELLO_OK` at once. Over it, a `HELLO` whose `cookie` is not valid for its source and nonce gets `HELLO_RETRY` with one, unsigned. The initiator resends `HELLO` with that cookie at once. Over the budget even for a valid cookie, the `HELLO` is dropped. So a spoofed flood costs one keyed hash per datagram, never a signature, and never starves the owner task.
5. `HELLO_OK` carries the cookie for this source and nonce. The initiator accepts it only when `nonce` is one of its pending ones and `sig` verifies under `dst`. The nonce makes it fresh: no clock is needed on this side.
6. The initiator answers with `HELLO_DONE`, signed over the same `dst`, `nonce` and `cookie`.
7. The responder checks a `HELLO_DONE` with no state, cheapest first: the `cookie` against this source and nonce in the current or previous bucket (2 keyed hashes at most), `dst` is itself, then one ed25519 verification under `src`. On a relay path `src` must equal the `RECV` `src`. Only then does it create or update the link peer (rules 10–13). Cost per `HELLO_DONE`: 2 keyed hashes, 1 verification, no signature. A spoofed source never passes the cookie, so it never costs a verification.
8. No reply is bigger than its request: `HELLO_RETRY` 33 and `HELLO_OK` 129 answer a 129-byte `HELLO`; `HELLO_DONE` gets no reply (Relay rule 23).
9. A `HELLO_DONE` replayed within the cookie window (up to 60 s) from the same source authenticates the same NodeId on the same path again. It is idempotent for a live peer. For a removed peer it brings back an unheld peer, counted against rule 12's bounds.

## Retransmits and budget

10. `HELLO` goes out at 0, 300 ms, 900 ms, 2.1 s and 4.5 s after the dial starts, until a `HELLO_OK` is accepted.
11. After `HELLO_DONE`, the initiator sends a `PEER_PING` on that path at once. It resends `HELLO_DONE` with that `PEER_PING` at each `TICK` until a `PEER_PONG` on that path answers. A responder answers pings only from peers with a session, so the `PEER_PONG` confirms it. A second `HELLO_OK` for the same nonce is answered with the same `HELLO_DONE`.
12. The QUIC Initial goes right behind `HELLO_DONE` (15-link.md, rule 15). Until the session exists the responder drops it, and quinn-proto retransmits it.
13. `DIAL_BUDGET` = 5 s covers everything from the start of the dial to an established QUIC connection: classification, registration, handshake and the QUIC handshake. A dial still open at its end fails.

## Link peers

14. A link peer is one authenticated NodeId: its `PeerAddr`, its paths, its candidates and `seq` guard (D63), its hold count, and a grace deadline.
15. A `PeerAddr` is a virtual address in `240.0.0.0/4`, port 1 (01-transport.md, Paths rule 8). It is drawn only when a handshake completes, never for an unauthenticated source. It is never reused: the next one counts up over the block's 2^28 addresses.
16. A peer is held while it has a QUIC connection, while a local dial for it runs, and for `PEER_GRACE` = `DIAL_BUDGET` after its handshake. A held peer is never evicted.
17. There is no idle removal: a session lives until eviction or `NO_SESSION`. At most `MAX_PEERS` = 4,096 live peers, of which at most 1,024 unheld. At most 64 unheld peers per source (rule 3's sources). When a bound is full, a new peer evicts the least recently active unheld peer of that bound; with none, its `HELLO_DONE` is dropped.
18. A new handshake from a known NodeId updates that peer: same `PeerAddr`, its path added. So a new port, a new network or a restart of the peer maps to the same peer, and QUIC never sees the change.
19. Paths: a direct path comes only from a completed handshake on that address, or from a signed candidate that answered a punch ping (13-path-control.md, rules 31–34). A relay path is the relay registration a handshake ran through. A peer may hold several relay paths, one per relay a handshake ran through; `select` picks among all paths (13-path-control.md, rule 21). A `RECV` from a relay that is no path of the peer is not taken, except the handshake messages.

## Admission

20. A raw datagram is taken when it comes from a direct path address of a peer, or it is one of:
    - `HELLO`, `HELLO_RETRY`, `HELLO_OK`, `HELLO_DONE` for a pending handshake or rule 2;
    - a `PEER_PING` or `PEER_PONG` from a signed candidate of a peer with a session (13-path-control.md, rules 3, 31);
    - a relay message from a relay the node holds or registers at (01-transport.md, Paths rule 10).
21. A raw `HELLO` is answered in direct-only mode from any source. In relay mode, only on a direct path or a candidate of a peer with a session (TBD 3 of 15-link.md).
22. Everything else is dropped, after rule 23.

## No session and re-handshakes

23. A `PEER_PING` or QUIC datagram from a source that is no path of a peer gets `NO_SESSION` on that path: raw to the source, or through `SEND` to the `RECV` `src`. At most 1 per second per source and 64 per second node-wide. It is 1 byte, so it never amplifies.
24. A `NO_SESSION` counts only from a path of a peer with a session. That side then re-handshakes at once on that path, as initiator, at most once per second per peer. On a relay path it sends `HELLO` through `SEND` to the peer's NodeId; on a direct path raw. Either side may do this: no contact is needed. A spoofed `NO_SESSION` costs one handshake.
25. The side that holds the contact also re-handshakes when every path to a held peer is dead, after 1, 2, 4, 5 s and then every 5 s, through the contact's relay.
26. A restarted node therefore resets its peers' old connections within 1 s plus 4 RTTs of their next `PEER_PING` (its `TICK`): `NO_SESSION`, the handshake, then the next QUIC packet meets the stateless reset key (12-node.md, rule 15). This holds whichever side restarted.

## Dial flow

`LinkHandle::reach(contact, pin)`, or `Transport::connect(NodeId)` (15-link.md, rule 19). Replaces specs/02-connectivity.md, rule 19a (D54 race) when it lands.

27. Resolve `host` once (rule 19a step 1).
28. Own home relay: run the handshake through the home registration.
29. Any other `host:port`, pinned or not, gets one flight toward it: a `HELLO` and the relay leg. The relay leg is a `REGISTER` signed over the pin when the host holds one, else an anonymous relay probe (Relay rule 29). A relay answers only the relay leg; the node answers only the `HELLO`. TBD 1 of 15-link.md (pending the owner): this classification, or the options listed there.
30. A `COOKIE` or `REG_OK` continues on the relay: register there (Relay rules 25–28), then run the handshake through `SEND`.
31. A `HELLO_OK` signed by the contact's NodeId makes a direct session. It wins over any relay answer: the relay leg stops, no pin is learned, and `Reached` reports a pin for this `host:port` as wrong (specs/02-connectivity.md, rule 21a).
32. A pin learned from a `COOKIE` is reported in `Reached` once the handshake through that relay completed.
33. No QUIC packet goes out before a session exists, so one NodeId never has two QUIC legs.
34. Through a relay, candidates and punching start once the link session exists (D63); `select` upgrades to a direct path and falls back to the relay.
35. Failure codes: a relay id mismatch gives `relay.id_mismatch`; a `HELLO_OK` signed by another key gives `transport.identity_mismatch`; anything else at the budget gives `transport.unreachable`.

## Exposure

Only the classification flight is anonymous: the `HELLO` names only the target, and the probe names nobody. On a relay path the dialer's `REGISTER` shows its NodeId to that relay, as before D64, and its `HELLO` inside `SEND` reaches the target with the dialer's NodeId as `RECV` `src`. A pinned relay sees the dialer's `REGISTER` before the classification ends.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Module: `lattice-link`, two-`LinkCore` harness unless named.

1. No `PeerAddr` and no peer state before a completed handshake (rules 7, 15). Check: `no_peer_addr_before_authentication`.
2. A forged or replayed-elsewhere `HELLO_OK` or `HELLO_DONE` opens nothing (rules 5, 7). Check: `a_forged_hello_ok_opens_nothing`, `a_hello_done_from_another_source_opens_nothing`.
3. A spoofed `HELLO` flood never costs more than `HELLO_SIGNS` signatures per second and never a verification (rules 3–4, 7). Check: proptest `a_hello_flood_stays_in_the_signing_budget`.
4. No reply is bigger than its request (rules 8, 23). Check: `no_link_reply_is_bigger_than_its_request`.
5. A held peer is never evicted; a flood from one source evicts only that source's unheld peers (rules 16–17). Check: `a_dial_in_progress_is_never_evicted`, `one_source_cannot_evict_another_sources_peers`.
6. A known NodeId keeps its `PeerAddr` across a new port (rule 18). Check: `a_new_port_maps_to_the_same_peer`.
7. A lost `HELLO`, `HELLO_OK` or `HELLO_DONE` delays the session by at most one retransmit gap (rules 10–11). Check: `a_lost_hello_done_is_resent_until_a_pong`.
8. A pinned `host:port` that answers as the node drops the pin (rule 31). Check: `a_direct_answer_at_a_pinned_host_reports_the_pin_wrong`; `latticed`: `the_pin_follows_the_host_until_a_direct_win`.
9. A restart of either side resets the old connection within 1 s plus 4 RTTs (rule 26). Check (`lattice-quic`, two-`Node` harness): `a_restarted_acceptor_resets_the_old_connection`, `a_restarted_dialer_resets_the_old_connection`.
10. Raw punch pings from a signed candidate are answered (rule 20). Check: `a_punch_ping_from_a_candidate_gets_its_pong`.
