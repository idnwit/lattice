# 16 — Link handshake, sessions, link peers and the dial flow (L1)

Status: draft (D64, proposed). All numbers are proposed.
Owns: the link handshake (Noise_IK as WireGuard), its DoS defense, link sessions and their records, link peers and their `PeerAddr`s, admission, re-handshakes, the dial flow. Crate boundary and API: [15-link.md](15-link.md). Paths and punching: [13-path-control.md](13-path-control.md) (D58, D63).

## Summary

Two nodes run a Noise_IK handshake before any QUIC packet, framed as WireGuard's: the initiator knows the responder's static key from the contact; the responder learns the initiator's.
`mac1` drops every message from a sender that does not know the receiver's NodeId. Under load, `mac2` and a cookie prove return routability before any Diffie-Hellman, and peers the host trusts keep a reserved share.
After the handshake, every link control message travels in an AEAD record under the session keys. No per-message signature is left.
A link peer and its `PeerAddr` exist only after key confirmation. QUIC keeps TLS on top (owner decision).

## Keys

1. The NodeId is the ed25519 public key in the contact `udp://<node id>@host:port`. The invite does not change.
2. The link's static X25519 key is the birational image of the node key: secret = the clamped scalar of the ed25519 seed (`SigningKey::to_scalar_bytes`), public = the Montgomery form of the NodeId (`VerifyingKey::to_montgomery`). Anyone with a NodeId computes its X25519 public key.
3. Compared: a separate X25519 key derived from the seed by a KDF cannot be computed from the NodeId, so the contact and the invite would have to carry it. The map keeps them, at the cost of one key used for EdDSA and X25519, as libsodium's `crypto_sign_ed25519_pk_to_curve25519` does. The handshake signs nothing, so no transcript is both signed and used in a Diffie-Hellman. Chosen: the map.
4. The map is many-to-one: `A` and `−A` share a Montgomery form, and so does `A + T` for an 8-torsion point `T`. So a NodeId is valid for the link only when its encoding is canonical, the point is not of small order, and it is torsion-free (`[ℓ]A` is the identity). This holds for a contact's NodeId and for the NodeId in an `INIT`. An invalid one fails a dial with `transport.unreachable` and drops an `INIT`.
5. Peers are keyed by their X25519 static key. The first confirmed session binds one NodeId to it; an `INIT` that names another NodeId for the same static key is dropped. Every Diffie-Hellman whose result is all zero (not contributory) aborts the handshake.
6. `lattice-key` documents every use of the node key (TLS raw public key, `REGISTER`, the stateless reset key, the link's X25519 key) and gains `NodeKey::x25519_secret` and `NodeId::x25519_public`, which applies rule 4.

## Wire

Peer control range `0x30`–`0x3F` (01-transport.md › Relay wire format); raw on a direct path or inside `SEND`/`RECV`. The relay binary does not change (Relay rule 5).

```
INIT          [0x33][sender 4][ephemeral 32][static 48][payload 60][hint 8][mac1 16][mac2 16]   185 bytes
RESP          [0x34][sender 4][receiver 4][ephemeral 32][empty 16][mac1 16][mac2 16]             89 bytes
COOKIE_REPLY  [0x36][receiver 4][nonce 24][cookie 32]                                            61 bytes
DATA          [0x35][receiver 4][counter 8][record n + 16]                                        29 + n bytes
UNKNOWN_INDEX [0x37][receiver 4]                                                                   5 bytes
```

7. Handshake: `Noise_IK_25519_ChaChaPoly_BLAKE2s`, prologue `lattice/1 link`. `static` is the initiator's X25519 public key, encrypted. `payload` is encrypted: the initiator's NodeId (32), its boot id (8, random per process start) and its `INIT` counter (4, per boot). The responder checks the NodeId by rules 4–5.
8. `sender` and `receiver` are random 32-bit session indexes. A node draws again when an index is in use by any of its live or half-open sessions.
9. `mac1` = keyed BLAKE2s-128 over the message up to `mac1`. Its key is BLAKE2s(`"mac1----"` || the X25519 public key of the message's receiver): the responder's for `INIT`, the initiator's for `RESP`. `mac2` = keyed BLAKE2s-128 up to `mac2`, key = the cookie; all zero without one.
10. Cookie = keyed BLAKE2s-128 of the source, key = a random secret replaced every 120 s. `COOKIE_REPLY` carries it under XChaCha20-Poly1305, key = BLAKE2s(`"cookie--"` || the sender's public key), random nonce, associated data = the `mac1` it answers. The source is the datagram's `ip:port`, or on a relay path the relay's `ip:port` and the `RECV` `src`.
11. `hint` = the first 8 bytes of BLAKE2s(`"lattice/1 link hint"` || DH(initiator static, responder static)), all zero for a first contact. Only the two peers can compute it. It names the pair, not a node.
12. `DATA` is ChaCha20-Poly1305 under the session key of `receiver`, nonce = `counter`. Its record is one inner message: `[kind 1][body]`.

| Inner kind | Body | Replaces |
|---|---|---|
| `0x01` `CONFIRM` | — | WireGuard's first keepalive: key confirmation |
| `0x02` `PING` | `t 8` | `PEER_PING` `0x30` (D58), from step 6 |
| `0x03` `PONG` | `t 8` | `PEER_PONG` `0x31`, from step 6 |
| `0x04` `CANDIDATES` | `seq 8`, `n 1`, `addr 18 × n` | Signed `CANDIDATES` `0x32` (D63, amended), from step 7 |

No reply is bigger than its request: `RESP` 89 and `COOKIE_REPLY` 61 answer a 185-byte `INIT`; a `PONG` is the size of its `PING`; `UNKNOWN_INDEX` 5 answers a `DATA` of at least 29 (Relay rule 23).

## DoS defense

13. Every `INIT` and `RESP` without a valid `mac1` is dropped: one keyed hash, no state. Only a sender that knows the receiver's NodeId passes.
14. Budget: at most `HANDSHAKES` = 128 `INIT`s per second node-wide (each costs 4 X25519 operations). It has three shares:
    - Trusted, 32 per second: an `INIT` whose `hint` names a pair the node knows. Known pairs are the host's trusted NodeIds (`LinkHandle::trust`: `worker/decks`, `deck/workers`) and every peer the node had a session with; one Diffie-Hellman per pair, cached. At most 4 per second per hint.
    - Proven, 64 per second: an `INIT` with a valid `mac2`, shared by fair queuing across sources.
    - Open, 32 per second: any other.
15. Over the open share, an `INIT` without a valid `mac2` gets a `COOKIE_REPLY` and nothing else: no Diffie-Hellman, no state. The initiator resends the `INIT` with `mac2` at once. So a spoofed source never costs a Diffie-Hellman, and the owner task never stalls.
16. Sources: IPv4 addresses, IPv6 /48s, and on a relay path each pair of relay registration and `RECV` `src`. Per source: at most 8 `INIT`s per second, counted only under load. At most 4,096 sources are tracked, least recently used evicted.
17. Bound under a flood: a reconnecting or paired peer passes through the trusted share whatever else arrives. A first contact (pairing) through a relay where an attacker holds `k` proven sources gets at least 64 / (k + 1) `INIT`s per second. Each source there needs a relay registration, and a relay admits at most 10 `REGISTER` per second per address (Relay rule 20).
18. Replay: at confirmation the responder stores the initiator's boot id and counter. It drops an `INIT` with the same boot id and a counter not above the stored one. No clock is involved, so a clock step never blocks a re-handshake. A replayed `INIT` from another boot passes this check, costs one Diffie-Hellman from its share, and never confirms: its sender lacks the ephemeral secret.

## Sessions

19. The responder answers an `INIT` with `RESP` and keeps a half-open session: at most 1,024 node-wide and 16 per source, each for `REKEY_TIMEOUT` = 5 s. A full table drops the oldest half-open session of the same source, else the `INIT`.
20. The initiator, on a valid `RESP`, holds the session. It sends `CONFIRM` at once, again right before its first QUIC datagram to the peer, and again 50 ms later. The responder confirms the session on the first `DATA` that decrypts under it; only then does it create or update the link peer.
21. `DATA` has a 2,048-counter replay window, as WireGuard's. A node sends on its newest confirmed session. It still receives on the one before for `REKEY_TIMEOUT` after the newer one was confirmed, so crossing `INIT`s and rekeys lose nothing. When both sides initiate at once, both sessions may confirm; each side then sends on the one it confirmed last, and the other ages out.
22. `DATA` with an unknown `receiver` is dropped and answered with `UNKNOWN_INDEX` naming that index. At most 1 per second per source (rule 16; on a relay path, per relay and `src`) and 64 per second node-wide.
23. `UNKNOWN_INDEX` only asks for a new handshake. It counts from a path of a peer whose remote index it names; that side then sends an `INIT` unless it sent one in the last second. It sends it on the path the `UNKNOWN_INDEX` came by, and also through the peer's relay path when the peer has one. It never removes a session or a peer. A forged one costs one handshake.
24. Rekey: the side that started a session rekeys it `REKEY_AFTER` = 120 s after its handshake, while the peer is held. An accepted `REG_OK` and a `NetworkChanged` make every held peer routed through that registration (for `NetworkChanged`: every held peer) rekey at once when its session is older than `REKEY_AFTER` or has no live keys.
25. Key life: an unheld session's keys die `REJECT_AFTER` = 180 s after its handshake; it gets no rekey. A held peer's last session stays valid until a newer one confirms, or until `SURVIVE_OUTAGE` = 120 s pass with no record from the peer. So an outage across the rekey moment keeps the old keys for the return (S13).
26. A wall clock jump of `WAKE_JUMP` ends every session older than `REJECT_AFTER` by the wall clock; rule 24 then rekeys its held peers at the next `REG_OK`.
27. A completed handshake for a peer with QUIC connections pokes them, on both sides: `Status{poke: true}` (12-node.md, rule 13).

## Retransmits

28. An `INIT` is resent with a fresh ephemeral, index and counter at 300 ms, 900 ms, 2.1 s and 4.5 s after the first, while no `RESP` came. A cookie that expired or a responder that restarted just costs the next `INIT`: every retry starts from the first message.
29. A dial stops at `DIAL_BUDGET` = 5 s, which runs until an established QUIC connection. A held peer's re-handshake retries after 1, 2, 4, 5 s, then every 5 s, and stops at `SURVIVE_OUTAGE`.
30. The responder drops a QUIC datagram that comes before the session is confirmed, with no reply and no handshake. Three `CONFIRM`s (rule 20) make that rare. When all three are lost, quinn-proto's retransmit of the Initial costs about 1 s more, and the next `DATA` confirms. A half-open session the responder never confirms ends at `REKEY_TIMEOUT`; the initiator's next `DATA` then gets `UNKNOWN_INDEX`, and rule 23 runs.

## Link peers

31. A link peer is one X25519 static key with a confirmed session: its NodeId, its `PeerAddr`, its paths, its candidates (D63), its hold state, and its grace deadline.
32. A `PeerAddr` comes from a pool of `MAX_PEERS` = 4,096 virtual addresses, `240.0.0.1` to `240.0.16.0`, port 1 (01-transport.md, Paths rule 8). It is taken only when a session is confirmed. It returns to the pool when its peer is removed and quinn-proto has forgotten every connection to it, so it is reused only when nothing names it.
33. Hold: a peer is connected while it has a QUIC connection, and held while it is connected, while a local dial for it runs, or for `PEER_GRACE` = 5 s after its first session. At most 16 peers per source are in grace. A held peer is never evicted.
34. Unheld peers: at most 1,024. A new peer over that evicts from the source with the most unheld peers, least recently active first. So a source evicts another source's peer only when that one holds more.
35. A new session for a known static key updates that peer: same `PeerAddr`. So a new port, a new network or a restart of the peer maps to the same peer, and QUIC never sees it.
36. Unheld peers get no pings and no rekeys: no traffic flows to a peer the node is not connected to.
37. Paths: a relay path is the relay registration a session's handshake ran through; a peer may hold one per relay. A direct path comes from a handshake on that address, or from a `PONG` that answered our `PING` to one of the peer's candidates (13-path-control.md, rule 31). An authenticated `PING` from a new address of a connected peer (NAT rebinding) gets its `PONG` and one `PING` back; that address becomes a path on its `PONG`.
38. Punching runs only for connected peers: a QUIC connection the host keeps, never a grace or dial hold. Rates and volume: 13-path-control.md, rules 28–30.

## Admission

39. A raw QUIC datagram is taken only from a path of a peer with a confirmed session; on a relay path only from a relay that is a path of that `src`. Others are dropped with no reply.
40. Raw `RESP`, `COOKIE_REPLY`, `DATA` and `UNKNOWN_INDEX` are taken from any source and checked by rules 13–23. A raw `INIT` is answered in direct-only mode from any source. In relay mode only on a path or a candidate of a connected peer (TBD 3 of 15-link.md); a restart on a punched path recovers through the relay path (rule 23).
41. Relay messages: from a relay the node holds or registers at (01-transport.md, Paths rule 10).

## Dial flow

`LinkHandle::reach(contact, pin)`, or `Transport::connect(NodeId)` (15-link.md, rule 19). Replaces specs/02-connectivity.md, rule 19a (D54 race) at step 6.

42. Resolve `host` once (rule 19a step 1). Own home relay: wait for its `REG_OK`, then the handshake through `SEND`.
43. Any other `host:port`, pinned or not, gets one flight (owner decision): an anonymous relay probe (Relay rule 29) and an `INIT`. A relay answers only the probe; the node only the `INIT`.
44. A `COOKIE` continues on the relay. With a pin, the dialer registers only when the `COOKIE`'s relay id equals the pin; another id counts as a mismatch (Relay rule 28). Without one, it registers with the `COOKIE`'s id. Then the handshake runs through `SEND`. So a signed `REGISTER` goes only to an address that answered as a relay, as under D54.
45. A valid `RESP` means the node answers at `host:port`, directly or through something that forwards for it. The session is direct; the relay leg stops; no pin is learned; `Reached` reports a pin for that `host:port` as wrong, since the dialer no longer uses it as a relay (specs/02-connectivity.md, rule 21a).
46. A pin learned from a `COOKIE` is reported in `Reached` once the session through that relay is confirmed. The host decides whether to keep it.
47. A session's relay path sends only while its registration holds a token. After `NetworkChanged`, `connect` waits for the registration's `REG_OK`. An extra registration that ended while the session lives is acquired and registered again first.
48. No QUIC packet goes out before a session, so one NodeId never has two QUIC legs.
49. Through a relay, candidates and punching start once the peer is connected (rule 38); `select` upgrades to a direct path and falls back to the relay.
50. Failure codes: a relay id mismatch gives `relay.id_mismatch`; anything else at the budget gives `transport.unreachable`. A key other than the contact's at `host:port` fails `mac1` there, so it looks unreachable (TBD 9 of 15-link.md).

## Exposure

- The `INIT`'s static key and NodeId are encrypted to the responder, so only the target learns the dialer's identity. A relay sees the dialer's NodeId only in a `REGISTER`, which goes only to an address that answered as a relay. `CANDIDATES` is encrypted, so a relay no longer sees LAN addresses (13-path-control.md › Limitations 7).
- `mac1` lets anyone who knows a NodeId learn whether that node answers at an address: any such sender can complete a handshake with its own key, as Noise_IK allows. The node authorizes after `accept`, as before.
- `hint` lets an observer on a direct path see that two handshakes belong to the same pair. On a relay path the relay sees both NodeIds already.
- Key compromise impersonation: whoever holds a node's static secret can pass the link handshake to it as any initiator (Noise_IK message 1). TLS on top still requires the initiator's own ed25519 signature, so no QUIC connection opens.

## Restarts

51. A restarted node first registers at its home relay; the relay drops `SEND` to it until then (Relay rule 12). Then a surviving peer's next `PING` (within one `TICK`) gets `UNKNOWN_INDEX`, the surviving side sends an `INIT` (rule 23), and the completed handshake pokes its connections (rule 27). The poke meets no connection at the restarted node, whose stateless reset goes back through the link.
52. Bound, whichever side restarted and for every surviving peer: within `TICK` plus 3 deck–worker RTTs after the restarted node's `REG_OK`. A restarted dialer also redials, which ends the same way.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Module: `lattice-link`, two-`LinkCore` harness unless named.

1. No peer, `PeerAddr` or path before key confirmation (rules 19–20, 32). Check: `no_peer_addr_before_confirmation`.
2. A message without a valid `mac1` costs one keyed hash and no state; under load, an `INIT` without `mac2` costs no Diffie-Hellman (rules 13–15). Check: proptest `a_spoofed_flood_costs_no_diffie_hellman`.
3. A trusted pair handshakes during a flood of proven and open `INIT`s from one relay (rules 14, 17). Check: `a_trusted_peer_reconnects_through_a_flooded_relay`; proptest `first_contact_gets_its_fair_share`.
4. A replayed `INIT` or `DATA` opens nothing and moves no path; a backward clock step blocks no handshake (rules 18, 21). Check: `a_replayed_init_opens_nothing`, `a_replayed_data_moves_no_path`, `a_clock_step_back_still_handshakes`.
5. Aliased NodeIds (`−A`, `A + T`, a non-canonical encoding) and all-zero Diffie-Hellman results are refused (rules 4–5). Check: `a_negated_node_id_is_refused`, `a_torsion_alias_is_refused`, `a_non_canonical_node_id_is_refused`, `a_low_order_ephemeral_aborts`.
6. No reply is bigger than its request (§ Wire). Check: `no_link_reply_is_bigger_than_its_request`.
7. Held peers are never evicted; a source evicts another's unheld peer only when that one holds more (rules 33–34). Check: `a_dial_in_progress_is_never_evicted`, `one_source_cannot_evict_another_sources_peers`, proptest over relay and address sources.
8. `PeerAddr`s never run out while peers are evicted, and none is reused while a connection names it (rule 32). Check: proptest `peer_addrs_recycle_only_when_unnamed`.
9. A known static key keeps its `PeerAddr` across a new port and a new session (rule 35). Check: `a_new_port_maps_to_the_same_peer`.
10. `UNKNOWN_INDEX` never removes a session or a peer (rule 23). Check: `unknown_index_only_starts_a_handshake`.
11. Every retransmit ends: a dial at `DIAL_BUDGET`, a re-handshake at `SURVIVE_OUTAGE` (rules 28–30). Check: `a_lost_resp_is_retried_from_the_init_until_the_budget`.
12. A completed handshake pokes the peer's connections on both sides (rule 27). Check (`lattice-quic`): `a_new_session_pokes_both_sides`.
13. A restart of either side resets every surviving peer's old connection within `TICK` plus 3 RTTs after its `REG_OK`, also on a punched direct path in relay mode (rules 23, 51–52). Check (`lattice-quic`): `a_restarted_acceptor_resets_two_decks`, `a_restarted_dialer_resets_the_old_connection`, `a_restart_on_a_punched_path_recovers_through_the_relay`.
14. Dial flow (specs/02-connectivity.md, rule 19b): no QUIC before a session; a signed `REGISTER` only after a matching `COOKIE`; a `RESP` at a pinned `host:port` reports the pin wrong (rules 43–48). Check: `no_quic_before_a_session`, `no_register_before_a_cookie`, `a_direct_answer_at_a_pinned_host_reports_the_pin_wrong`; `latticed` (step 6): `the_pin_follows_the_host_until_a_direct_win`.
15. Punching only for connected peers, within 13-path-control.md, rule 30's volume. Check: `a_grace_peer_never_punches`, proptest `punch_volume_stays_bounded`.
16. An outage across the rekey moment recovers on the old keys (rules 24–25; S13). Check (`lattice-quic`): `an_outage_across_the_rekey_keeps_the_session`.
