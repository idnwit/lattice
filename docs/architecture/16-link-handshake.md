# 16 — Link handshake, sessions, link peers and the dial flow (L1)

Status: draft (D64, proposed). All numbers are proposed.
Owns: the link handshake (Noise_IK as WireGuard), its DoS defense, link sessions and their control messages, link peers and their `PeerAddr`s, admission, re-handshakes, the dial flow. Crate boundary and API: [15-link.md](15-link.md). Paths and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

Two nodes run a Noise_IK handshake before any QUIC packet, framed as WireGuard's: the initiator knows the responder's static key from the contact; the responder learns the initiator's.
`mac1` drops every message from a sender that does not know the responder's key; under load, `mac2` and a cookie reply prove return routability before any Diffie-Hellman.
After the handshake, every link control message travels in an AEAD record under the session keys. No per-message signature is left.
A link peer and its `PeerAddr` exist only after key confirmation. QUIC keeps TLS on top (owner decision).

## Keys

1. The NodeId is the ed25519 public key in the contact `udp://<node id>@host:port`. The invite does not change.
2. The link's static X25519 key is the birational image of the node key: secret = the clamped scalar of the ed25519 seed (`SigningKey::to_scalar_bytes`), public = the Montgomery form of the NodeId (`VerifyingKey::to_montgomery`). Anyone with a NodeId computes its X25519 public key.
3. Compared: a separate X25519 key derived from the seed by a KDF cannot be computed from the NodeId, so the contact and the invite would have to carry it. The birational map keeps them, at the cost of one key used for EdDSA and X25519. That use is common practice (libsodium's `crypto_sign_ed25519_pk_to_curve25519`); the protocols never sign or DH the same transcript. Chosen: the map.
4. A NodeId whose point is invalid or of small order has no X25519 key: a dial to it fails with `transport.unreachable`, and an `INIT` naming one is dropped.
5. `lattice-key` documents every use of the node key (TLS raw public key, `REGISTER`, the stateless reset key, the link's X25519 key) and gains `NodeKey::x25519_secret` and `NodeId::x25519_public`. The handshake signs nothing, so no signature context of the link can collide with another.

## Wire

Peer control range `0x30`–`0x3F` (01-transport.md › Relay wire format); raw on a direct path or inside `SEND`/`RECV`. The relay binary does not change (Relay rule 5).

```
INIT          [0x33][sender 4][ephemeral 32][static 48][payload 60][mac1 16][mac2 16]   177 bytes
RESP          [0x34][sender 4][receiver 4][ephemeral 32][empty 16][mac1 16][mac2 16]      89 bytes
COOKIE_REPLY  [0x36][receiver 4][nonce 24][cookie 32]                                     61 bytes
DATA          [0x35][receiver 4][counter 8][record n + 16]                                 29 + n bytes
UNKNOWN_INDEX [0x37][receiver 4]                                                            5 bytes
```

6. Handshake: `Noise_IK_25519_ChaChaPoly_BLAKE2s`, prologue `lattice/1 link`. `static` is the initiator's X25519 public key, encrypted (32 + 16). `payload` is encrypted (44 + 16): the initiator's NodeId (32) and a TAI64N timestamp (12). The responder checks that the NodeId maps to `static` (rule 2).
7. `sender` and `receiver` are random 32-bit session indexes, as WireGuard's.
8. `mac1` = keyed BLAKE2s-128 over the message up to `mac1`, key = BLAKE2s(`"mac1----"` || responder X25519 public key). `mac2` = keyed BLAKE2s-128 up to `mac2`, key = the cookie; all zero without one.
9. Cookie = keyed BLAKE2s-128 of the source, key = a random secret replaced every 120 s. `COOKIE_REPLY` carries it under XChaCha20-Poly1305, key = BLAKE2s(`"cookie--"` || responder public key), random nonce, associated data = the `mac1` it answers. The source is the datagram's `ip:port`, or on a relay path the relay's `ip:port` and the `RECV` `src`.
10. `DATA` is ChaCha20-Poly1305 under the session key of `receiver`, nonce = `counter`. Its record is one inner message: `[kind 1][body]`.

| Inner kind | Body | Replaces |
|---|---|---|
| `0x01` `CONFIRM` | — | WireGuard's first keepalive: key confirmation |
| `0x02` `PING` | `t 8` | `PEER_PING` `0x30` (D58) |
| `0x03` `PONG` | `t 8` | `PEER_PONG` `0x31` |
| `0x04` `CANDIDATES` | `seq 8`, `n 1`, `addr 18 × n` | Signed `CANDIDATES` `0x32` (D63, amended) |

No reply is bigger than its request: `RESP` 89 and `COOKIE_REPLY` 61 answer a 177-byte `INIT`; a `PONG` is the size of its `PING`; `UNKNOWN_INDEX` 5 answers a `DATA` of at least 29 (Relay rule 23).

## DoS defense

11. Every `INIT` and `RESP` without a valid `mac1` is dropped: one keyed hash, no state. Only a sender that knows the responder's NodeId passes, and a contact names it.
12. Load: the node does at most `HANDSHAKES` = 128 `INIT`s per second node-wide (each costs 4 X25519 operations). Half of it is reserved for messages with a valid `mac2`.
13. Over the unreserved half, an `INIT` without a valid `mac2` gets a `COOKIE_REPLY` and nothing else: no Diffie-Hellman, no state. The initiator resends the `INIT` with `mac2` at once. So a spoofed source never costs a Diffie-Hellman, and the owner task never stalls.
14. Per source: at most 8 `INIT`s per second, burst 16, counted only under load. Sources are IPv4 addresses, IPv6 /48s, or a relay registration (its `ip:port`); a relay `src` is not a source, since NodeIds are free. At most 4,096 sources are tracked, least recently used evicted. Hosts behind one IPv4 address (carrier-grade NAT) share a budget only under load; cookie-proven ones keep the reserved half.
15. Replay: the responder keeps the newest timestamp per initiator NodeId while the peer lives, and drops an `INIT` that is not newer. A replayed `INIT` of a removed peer gets a `RESP` its sender cannot use: no session ever forms without the initiator's ephemeral secret.

## Sessions

16. The responder answers an `INIT` with `RESP` and keeps a half-open session: at most 1,024 node-wide and 16 per source, each for `REKEY_TIMEOUT` = 5 s. A full table drops the oldest half-open session of the same source, else the `INIT`.
17. The initiator, on a valid `RESP`, holds the session and sends `CONFIRM` at once. The responder confirms the session on the first `DATA` that decrypts under it. Only then does it create or update the link peer.
18. `DATA` has a 2,048-counter replay window, as WireGuard's. `DATA` with an unknown `receiver` is dropped and answered with `UNKNOWN_INDEX` naming that index, at most once per second per source and 64 per second node-wide.
19. `UNKNOWN_INDEX` only asks for a new handshake: it counts from a path of a peer whose remote index it names, and then that side sends an `INIT` unless it sent one in the last second. It never removes a session or a peer. A forged one costs one handshake.
20. Held sessions rekey `REKEY_AFTER` = 120 s after their handshake, the side that started it first. Session keys die `REJECT_AFTER` = 180 s after their handshake. An unheld session is never rekeyed and dies with its keys.
21. A completed handshake for a peer with QUIC connections pokes them, on both sides: `Status{poke: true}` (12-node.md, rule 13). A wall clock jump of `WAKE_JUMP` ends every session older than `REJECT_AFTER` by the wall clock, and its held peers re-handshake at once.

## Retransmits

22. An `INIT` is resent with a fresh ephemeral, index and timestamp at 300 ms, 900 ms, 2.1 s and 4.5 s after the first, while no `RESP` came. A cookie that expired or a responder that restarted just costs the next `INIT`: every retry starts from the first message.
23. A dial stops at `DIAL_BUDGET` = 5 s, which runs until an established QUIC connection. A held peer's re-handshake retries after 1, 2, 4, 5 s, then every 5 s, and stops at `SURVIVE_OUTAGE` = 120 s.
24. `CONFIRM` is sent once; any later `DATA` confirms too, and a held peer pings every `TICK`. If neither reaches the responder within `REKEY_TIMEOUT`, its half-open session ends, the initiator's next `DATA` gets `UNKNOWN_INDEX`, and rule 19 runs.
25. The QUIC Initial goes right behind `CONFIRM`. A responder without the session yet drops it with no reply and no handshake; quinn-proto retransmits it.

## Link peers

26. A link peer is one NodeId with a confirmed session: its `PeerAddr`, its paths, its candidates (D63), its hold count, and its grace deadline.
27. A `PeerAddr` comes from a pool of `MAX_PEERS` = 4,096 virtual addresses, `240.0.0.1` to `240.0.16.0`, port 1 (01-transport.md, Paths rule 8). It is taken only when a session is confirmed. It returns to the pool when its peer is removed and quinn-proto has forgotten every connection to it, so it is reused only when nothing names it.
28. A peer is held while it has a QUIC connection, while a local dial for it runs, and for `PEER_GRACE` = 5 s after its first session; at most 16 peers per source are in grace. A held peer is never evicted.
29. Unheld peers: at most 1,024. A new peer over that evicts from the source with the most unheld peers, least recently active first. So a source evicts another source's peer only when that one holds more. Peers reached through one relay count as that relay's source.
30. A new session for a known NodeId updates that peer: same `PeerAddr`. So a new port, a new network or a restart of the peer maps to the same peer, and QUIC never sees it.
31. Unheld peers get no pings and no rekeys: no traffic flows to a peer the node is not connected to.
32. Paths: a relay path is the relay registration a session's handshake ran through; a peer may hold one per relay. A direct path comes from a handshake on that address, or from a `PONG` that answered our `PING` to a candidate the peer sent in `CANDIDATES` (13-path-control.md, rule 31). An authenticated `PING` from a new address of a held peer (NAT rebinding) gets its `PONG` and one `PING` back; that address becomes a path on its `PONG`.
33. Punching runs only for held peers. A peer's `CANDIDATES` is taken at most once per 5 s, and a punch round toward it at most once per 30 s, unless the node's own network changed. A round stops per candidate at its first `PONG`. So one held peer can make the node send at most 400 datagrams of ≤ 45 bytes per 30 s, to addresses it named.

## Admission

34. A raw QUIC datagram is taken only from a path of a peer with a confirmed session; on a relay path only from a relay that is a path of that `src`. Others are dropped with no reply.
35. Raw `INIT`, `RESP`, `COOKIE_REPLY`, `DATA` and `UNKNOWN_INDEX` are taken from any source and checked by rules 11–19. In relay mode a raw `INIT` is answered only on a path or a candidate of a held peer (TBD 3 of 15-link.md); direct-only mode answers any.
36. Relay messages: from a relay the node holds or registers at (01-transport.md, Paths rule 10).

## Dial flow

`LinkHandle::reach(contact, pin)`, or `Transport::connect(NodeId)` (15-link.md, rule 19). Replaces specs/02-connectivity.md, rule 19a (D54 race) at step 6.

37. Resolve `host` once (rule 19a step 1). Own home relay: register (or wait for its `REG_OK`), then the handshake through `SEND`.
38. Any other `host:port`, pinned or not, gets one flight (owner decision): an `INIT` and the relay leg. The relay leg is a `REGISTER` signed over the pin when the host holds one, else an anonymous relay probe (Relay rule 29). A relay answers only the relay leg; the node only the `INIT`.
39. A `COOKIE` or `REG_OK` continues on the relay: register there (Relay rules 25–28), then the handshake through `SEND`.
40. A valid `RESP` means the node answers at `host:port`, directly or through something that forwards for it. The session is direct; the relay leg stops; no pin is learned; `Reached` reports a pin for that `host:port` as wrong, since the dialer no longer uses it as a relay (specs/02-connectivity.md, rule 21a).
41. A pin learned from a `COOKIE` is reported in `Reached` once the session through that relay is confirmed.
42. A session's relay path sends only while its registration holds a token. After `NetworkChanged`, `connect` waits for the registration's `REG_OK`. An extra registration that ended while the session lives is acquired and registered again first.
43. No QUIC packet goes out before a session, so one NodeId never has two QUIC legs.
44. Through a relay, candidates and punching start once the peer is held (rule 33); `select` upgrades to a direct path and falls back to the relay.
45. Failure codes: a relay id mismatch gives `relay.id_mismatch`; an `INIT` whose `RESP` does not decrypt under the contact's key gives no session, so the dial ends `transport.unreachable` at the budget (TBD 9 of 15-link.md).

## Exposure

The `INIT`'s static key and NodeId are encrypted to the responder, so only the target learns the dialer's identity, on any path. The relay leg shows the dialer's NodeId only in a pinned `REGISTER`, and on a relay path in its `REGISTER` there, as before D64. `CANDIDATES` is encrypted, so a relay no longer sees LAN addresses (13-path-control.md › Limitations 7).

## Restarts

46. A restarted node first registers at its home relay; the relay drops `SEND` to it until then (Relay rule 12). Then the surviving side's next `PING` (within one `TICK`) gets `UNKNOWN_INDEX`, the surviving side sends an `INIT`, and the completed handshake pokes its connections (rule 21). The poke meets no connection at the restarted node, whose stateless reset goes back through the link.
47. Bound, whichever side restarted: within `TICK` plus 3 deck–worker RTTs after the restarted node's `REG_OK`. A restarted dialer also redials, which ends the same way.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Module: `lattice-link`, two-`LinkCore` harness unless named.

1. No peer, `PeerAddr` or path before key confirmation (rules 16–17, 27). Check: `no_peer_addr_before_confirmation`.
2. A message without a valid `mac1` costs one keyed hash and no state; under load, an `INIT` without `mac2` costs no Diffie-Hellman (rules 11–13). Check: proptest `a_spoofed_flood_costs_no_diffie_hellman`.
3. A replayed `INIT` or `DATA` opens nothing and moves no path (rules 15, 18). Check: `a_replayed_init_opens_nothing`, `a_replayed_data_moves_no_path`.
4. No reply is bigger than its request (§ Wire). Check: `no_link_reply_is_bigger_than_its_request`.
5. Held peers are never evicted; a source evicts another's unheld peer only when that one holds more (rules 28–29). Check: `a_dial_in_progress_is_never_evicted`, `one_source_cannot_evict_another_sources_peers`, proptest over relay and address sources.
6. `PeerAddr`s never run out while peers are evicted, and none is reused while a connection names it (rule 27). Check: proptest `peer_addrs_recycle_only_when_unnamed`.
7. A known NodeId keeps its `PeerAddr` across a new port and a new session (rule 30). Check: `a_new_port_maps_to_the_same_peer`.
8. `UNKNOWN_INDEX` never removes a session or a peer (rule 19). Check: `unknown_index_only_starts_a_handshake`.
9. Every retransmit ends: a dial at `DIAL_BUDGET`, a re-handshake at `SURVIVE_OUTAGE` (rules 22–24). Check: `a_lost_resp_is_retried_from_the_init_until_the_budget`.
10. A completed handshake pokes the peer's connections on both sides (rule 21). Check (`lattice-quic`): `a_new_session_pokes_both_sides`.
11. A restart of either side resets the old connection within `TICK` plus 3 RTTs after its `REG_OK` (rule 47). Check (`lattice-quic`): `a_restarted_acceptor_resets_the_old_connection`, `a_restarted_dialer_resets_the_old_connection`.
12. Dial flow (specs/02-connectivity.md, rule 19b): no QUIC before a session; a `RESP` at a pinned `host:port` reports the pin wrong (rules 38–43). Check: `no_quic_before_a_session`, `a_direct_answer_at_a_pinned_host_reports_the_pin_wrong`; `latticed` (step 6): `the_pin_follows_the_host_until_a_direct_win`.
13. Punching sends at most rule 33's volume per held peer and none for an unheld one. Check: proptest `punch_volume_stays_bounded`.
