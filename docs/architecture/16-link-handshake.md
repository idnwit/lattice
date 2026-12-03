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
2. The link's static X25519 key is the birational image of the node key. Secret = the first 32 bytes of SHA-512 of the ed25519 seed, unreduced and unclamped (`SigningKey::to_scalar_bytes`); X25519 clamps it on every use (RFC 7748). Public = the Montgomery form of the NodeId (`VerifyingKey::to_montgomery`). Anyone with a NodeId computes its X25519 public key. Step 2's known-answer tests: the public key equals libsodium's `crypto_sign_ed25519_pk_to_curve25519`, and the secret, once clamped, equals libsodium's `crypto_sign_ed25519_sk_to_curve25519`, which clamps its output.
3. Compared: a separate X25519 key derived from the seed by a KDF cannot be computed from the NodeId, so the contact and the invite would have to carry it. The map keeps them, at the cost of one key used for EdDSA and X25519, as libsodium's `crypto_sign_ed25519_pk_to_curve25519` does. The handshake signs nothing, so no transcript is both signed and used in a Diffie-Hellman. Chosen: the map.
4. The map is not one-to-one. `A` and `−A` have the same Montgomery form. `A + T`, for an 8-torsion point `T`, has another one but gives the same X25519 results, since clamping makes every scalar a multiple of 8. So a NodeId is valid for the link only when its encoding is canonical, the point is not of small order, and it is torsion-free (`[ℓ]A` is the identity); this refuses `A + T` and non-canonical encodings. It holds for a contact's NodeId and for the NodeId in an `INIT`. An invalid one fails a dial with `transport.unreachable` and drops an `INIT`. `−A` passes, being canonical and torsion-free: only `A`'s holder can complete a handshake for it (rule 7) or sign for it in TLS (by negating its scalar), so `−A` is one more identity of that holder, worth no more than a fresh key. Rule 5 keeps one peer per static key.
5. Peers are keyed by NodeId. By rule 7 a NodeId has exactly one static key; two NodeIds share one only as `A` and `−A`. While a peer for one lives, an `INIT` that names the other is dropped. Every Diffie-Hellman whose result is all zero (not contributory) aborts the handshake.
6. `lattice-key` documents every use of the node key (TLS raw public key, `REGISTER`, the stateless reset key, the link's X25519 key) and gains `NodeKey::x25519_secret` and `NodeId::x25519_public`, which applies rule 4, and `tag_key` and `tag` (rule 11), so the step-2 known-answer tests live beside the conversions and `lattice-relay-proto` stays free of crypto.

## Wire

Peer control range `0x30`–`0x3F` (01-transport.md › Relay wire format); raw on a direct path or inside `SEND`/`RECV`. The relay binary does not change (Relay rule 5).

```
INIT          [0x33][sender 4][ephemeral 32][static 48][payload 60][tag 8][mac1 16][mac2 16]   185 bytes
RESP          [0x34][sender 4][receiver 4][ephemeral 32][empty 16][mac1 16][mac2 16]             89 bytes
COOKIE_REPLY  [0x36][receiver 4][nonce 24][cookie 32]                                            61 bytes
DATA          [0x35][receiver 4][counter 8][record n + 16]                                        29 + n bytes
UNKNOWN_INDEX [0x37][receiver 4]                                                                   5 bytes
```

7. Handshake: `Noise_IK_25519_ChaChaPoly_BLAKE2s`, prologue `lattice/1 link`. `static` is the initiator's X25519 public key, encrypted. `payload` is encrypted: the initiator's NodeId (32), its boot id (8, random per process start) and its `INIT` counter (4, per boot). The responder checks the NodeId by rule 4, then drops the `INIT` unless the decrypted `static` equals `NodeId::x25519_public` of that NodeId, then applies rule 5. On a relay path it also drops the `INIT` when that NodeId differs from the `RECV` `src`, the NodeId the relay authenticated. So the NodeId `accept` yields is the one whose key ran the handshake.
8. `sender` and `receiver` are random 32-bit session indexes. A node draws again when an index is in use by any of its live or half-open sessions.
9. `mac1` = keyed BLAKE2s-128 over the message up to `mac1`. Its key is BLAKE2s(`"mac1----"` || the X25519 public key of the message's receiver): the responder's for `INIT`, the initiator's for `RESP`. `mac2` = keyed BLAKE2s-128 up to `mac2`, key = the cookie; all zero without one. `RESP`'s `mac2` is always zero: an initiator never sends a `COOKIE_REPLY`, since it holds state for its `INIT` anyway.
10. Cookie = keyed BLAKE2s-128 of the source, key = a random secret replaced every 120 s. `COOKIE_REPLY` carries it under XChaCha20-Poly1305, key = BLAKE2s(`"cookie--"` || the public key of the `COOKIE_REPLY`'s sender, the responder), random nonce, associated data = the `mac1` it answers. The source is the datagram's `ip:port`, or on a relay path the relay's `ip:port` and the `RECV` `src`.
11. `tag` marks an `INIT` of a trusted pair (rule 14). Both sides derive `tag_key` = BLAKE2s-256(`"lattice/1 link tag key"` || DH(own static, peer static)), the same on both sides. `tag` = keyed BLAKE2s with key `tag_key` and an 8-byte output (RFC 7693 `nn` = 8, not a truncation) over `"lattice/1 link tag"` || the responder's static public key (32) || `ephemeral` (32) || `sender` (4). The initiator sets it when it trusts the responder (`LinkHandle::trust`), else fills it with 8 random bytes. The codec reads it as 8 opaque bytes. Only the pair can compute it, `mac1` covers it, and it changes with every `INIT`, so it neither links two `INIT`s nor shows whether a pair is trusted. Step 2's known-answer vectors pin it (`lattice-key`, rule 6).
12. `DATA` is ChaCha20-Poly1305 under the session key of `receiver`, nonce = `counter`. `counter` is big-endian on the wire (01-transport.md › Fields); the AEAD nonce follows Noise's ChaChaPoly rule, 32 zero bits then `counter` as a 64-bit little-endian integer, as WireGuard does. Its record is one inner message: `[kind 1][body]`.

| Inner kind | Body | Replaces |
|---|---|---|
| `0x01` `CONFIRM` | — | WireGuard's first keepalive: key confirmation |
| `0x02` `PING` | `t 8` | `PEER_PING` `0x30` (D58), from step 6 |
| `0x03` `PONG` | `t 8` | `PEER_PONG` `0x31`, from step 6 |
| `0x04` `CANDIDATES` | `seq 8`, `n 1`, `addr 18 × n` | Signed `CANDIDATES` `0x32` (D63, amended), from step 7 |
| `0x05` `CANDIDATES_ACK` | `seq 8` | New: acks a `CANDIDATES` (13-path-control.md, rule 28), from step 7 |

No reply is bigger than its request: `RESP` 89 and `COOKIE_REPLY` 61 answer a 185-byte `INIT`; a `PONG` is the size of its `PING`; `UNKNOWN_INDEX` 5 answers a `DATA` of at least 29 (Relay rule 23).

## DoS defense

13. Every `INIT` and `RESP` without a valid `mac1` is dropped: one keyed hash, no state. Only a sender that knows the receiver's NodeId passes.
14. Budget: at most `HANDSHAKES` = 128 `INIT`s per second node-wide (each costs 4 X25519 operations). It has three shares:
    - Trusted, 32 per second: an `INIT` whose `tag` verifies under the `tag_key` of a NodeId the host trusts. Trusted NodeIds come only from the host (`LinkHandle::trust`: `worker/decks`, `deck/workers`), at most `MAX_TRUSTED` = 256; a session alone never makes a NodeId trusted. Each `tag_key` costs one Diffie-Hellman when the set changes and is cached. A `tag` is checked only under load and against at most the keys its source names: on a relay path, the `tag_key` of the `RECV` `src` NodeId when it is trusted (one keyed hash); on a direct path, the trusted peers whose paths or candidates hold the source `ip:port`, at most 4, most recently active first. Any other `INIT` counts as untagged. At most 4 per second per trusted NodeId. A cache of the `ephemeral`s of the last 1,024 tagged `INIT`s marks a replay: an `INIT` whose `ephemeral` is cached counts as untagged and falls through, as do tagged `INIT`s over these limits, to the proven share. So a trusted peer that reconnects directly from a new address takes the proven share for that `INIT`.
    - Proven, 64 per second: an `INIT` with a valid `mac2`, shared by fair queuing across sources. Such an `INIT` waits in one round-robin queue, one per source: a newer `INIT` replaces its source's queued one and keeps its place. The queue holds at most 64 sources and is served one `INIT` every 15.625 ms (64 slots per 1 s window); an `INIT` over its source's 8 per second (rule 16) is dropped without using a slot. A queued `INIT` is answered when its slot comes, at the latest at the core's next deadline.
    - Open, 32 per second: any other. "Under load" means the open share is used up in the current 1 s window.
15. Over the open share, an `INIT` without a valid `mac2` gets a `COOKIE_REPLY` and nothing else: no Diffie-Hellman, no state. The initiator resends the `INIT` with `mac2` at once. So a spoofed source never costs a Diffie-Hellman, and the owner task never stalls.
16. Sources: IPv4 addresses, IPv6 /48s, and on a relay path each pair of relay registration and `RECV` `src`. Per source: at most 8 `INIT`s per second, counted only under load. Per-source counts last one 1 s window, so at most 64 sources are tracked per count (the proven slots, rule 14, and `UNKNOWN_INDEX`, rule 22) and none is evicted.
17. Bound under a flood: a trusted peer passes through the trusted share whatever else arrives. Replaying a tagged `INIT` older than the ephemeral cache can use up that peer's 4 per second; its `INIT`s then fall through to the proven share like any proven source. A first contact (pairing) through a relay where an attacker holds `k` proven sources gets at least min(8, ⌊64 / (k + 1)⌋) `INIT`s in every 1 s window while it always has an `INIT` waiting, the cap of 8 being rule 16, even when the attacker changes `k` every window. `k` counts the attacker sources that send or still wait in the queue in that window. A per-`INIT` yes or no cannot keep this bound: the first sources of a window would each be owed a share that later ones need. The queue keeps it, since a waiting source is served at least once per round of the sources queued with it. A real initiator sends at most 5 `INIT`s in 4.5 s (rule 28), so for it the bound means: each `INIT` it sends is answered within one round of the queue, at most 64 slots (1 s). Accepted: a newer `INIT` replaces its source's queued one without a newness check, since its boot id and counter are readable only after a Diffie-Hellman. So a spoofer on the path can swap in an older captured `INIT` of the same source; that `INIT` fails rule 18 or never confirms, and costs the initiator one retry (rule 28). Each source there needs a relay registration, and a relay admits at most 10 `REGISTER` per second per address (Relay rule 20).
18. Replay: at confirmation the responder stores the initiator's boot id and counter. It drops an `INIT` with the same boot id and a counter not above the stored one. No clock is involved, so a clock step never blocks a re-handshake. A replayed `INIT` from another boot passes this check, costs one Diffie-Hellman from its share, and never confirms: its sender lacks the ephemeral secret.

## Sessions

19. The responder answers an `INIT` with `RESP` and keeps a half-open session: at most 1,024 node-wide and 16 per source, each for `REKEY_TIMEOUT` = 5 s. A full table drops the oldest half-open session of the same source, else the `INIT`.
20. The initiator, on a valid `RESP`, holds the session. It sends `CONFIRM` at once, again right before its first QUIC datagram to the peer, and again 50 ms later. That QUIC datagram waits in a queue of at most `HELD_MAX` = 8 (proposed) for the next `poll_transmit`; past it the oldest is lost, and QUIC resends it. Check: `two_held_quic_datagrams_both_go_out`. The responder confirms the session on the first `DATA` that decrypts under it; only then does it create or update the link peer.
21. `DATA` has a 2,048-counter replay window, as WireGuard's. A node sends on its newest confirmed session. It still receives on the one before for `REKEY_TIMEOUT` after the newer one was confirmed, so crossing `INIT`s and rekeys lose nothing. When both sides initiate at once, both sessions may confirm. Among sessions confirmed within `REKEY_TIMEOUT` of each other, both sides send on the one whose initiator has the lower static public key (bytewise), and the other ages out. So crossing handshakes converge on one session, and only its initiator rekeys it (rule 24). Each side measures the window by its own confirm times, so near its edge the two may pick differently; when the other session ages out, its `DATA` gets `UNKNOWN_INDEX` and a fresh `INIT` (rule 23) leaves one session.
22. `DATA` with an unknown `receiver` is dropped and answered with `UNKNOWN_INDEX` naming that index. At most 1 per second per source (rule 16; on a relay path, per relay and `src`) and 64 per second node-wide.
23. `UNKNOWN_INDEX` only asks for a new handshake. It counts from a path of a peer whose remote index it names; that side then sends an `INIT` unless it sent one in the last second. It sends it on the path the `UNKNOWN_INDEX` came by, and also through the peer's relay path when the peer has one. It never removes a session or a peer. A forged one costs one handshake.
24. Rekey: the side that started a session rekeys it `REKEY_AFTER` = 120 s after its handshake, while the peer is held. An accepted `REG_OK` and a `NetworkChanged` make every held peer routed through that registration (for `NetworkChanged`: every held peer) rekey at once when its session is older than `REKEY_AFTER` or has no live keys.
25. Key life: an unheld session's keys die `REJECT_AFTER` = 180 s after its handshake; it gets no rekey. A held peer's last session stays valid until a newer one confirms, or until `SURVIVE_OUTAGE` = 120 s pass with no record from the peer. So an outage across the rekey moment keeps the old keys for the return (S13). Hard cap: no session sends after `REJECT_AFTER_MAX` = 360 s (2 × `REJECT_AFTER`) from its handshake, held or not. So a path that drops only `INIT`s cannot keep old keys in use. At the hard age the session ends, but not the peer: it keeps its `PeerAddr` and re-handshakes (rule 29). A confirmed session resumes the same connection, as in S13; else QUIC's idle timeout ends the connection `SURVIVE_OUTAGE` later, the peer is unheld, and the host redials, as in S5. Ending the peer at once was rejected: it would drop a connection that a late `INIT` could still save, and the idle timeout already bounds the wait.
26. A wall clock jump of `WAKE_JUMP` ends every session older than `REJECT_AFTER` by the wall clock; rule 24 then rekeys its held peers at the next `REG_OK`. The wake then runs the `NetworkChanged` rules (10-netcore.md, rule 9): every registration turns suspect and registers at once. Check: `a_wall_clock_jump_on_any_event_is_a_wake`.
27. A completed handshake for a peer with QUIC connections pokes them, on both sides: `Status{poke: true}` (12-node.md, rule 13).

## Retransmits

28. An `INIT` is resent with a fresh ephemeral, index and counter at 300 ms, 900 ms, 2.1 s and 4.5 s after the first, while no `RESP` came. A cookie that expired or a responder that restarted just costs the next `INIT`: every retry starts from the first message. A forged `RESP` costs the same: its `mac1` key is public and its `receiver` index travels in the clear, so an attacker who sees the `INIT` can send one that passes `mac1` and fails to decrypt. The initiator then drops that handshake, since a `HandshakeState` is never reused after an error (15-link.md › Crypto crate, RUSTSEC-2026-0626), and the next resend of this rule starts a new one.
29. A dial stops at `DIAL_BUDGET` = 5 s, which runs until an established QUIC connection. A held peer's re-handshake retries after 1, 2, 4, 5 s, then every 5 s, until a session confirms or the peer is no longer held, at the latest when QUIC's idle timeout (`SURVIVE_OUTAGE`) ends its connection.
30. The responder drops a QUIC datagram that comes before the session is confirmed, with no reply and no handshake. Three `CONFIRM`s (rule 20) make that rare. When all three are lost, quinn-proto's retransmit of the Initial costs about 1 s more, and the next `DATA` confirms. A half-open session the responder never confirms ends at `REKEY_TIMEOUT`; the initiator's next `DATA` then gets `UNKNOWN_INDEX`, and rule 23 runs.

## Link peers

31. A link peer is one NodeId with a confirmed session: its static key, its `PeerAddr`, its paths, its candidates (D63), its hold state, and its grace deadline.
32. A `PeerAddr` comes from a pool of `MAX_PEERS` = 4,096 virtual addresses, `240.0.0.1` to `240.0.16.0`, port 1 (01-transport.md, Paths rule 8). It is taken only when a session is confirmed. It returns to the pool when its peer is removed and quinn-proto has forgotten every connection to it, so it is reused only when nothing names it. `MAX_TRUSTED` = 256 of them are reserved for trusted NodeIds; the rest are shared. A peer whose NodeId leaves the trusted set keeps its address, which counts as shared from then on, so the reserve stays free for newly trusted NodeIds. `trust` with more than `MAX_TRUSTED` NodeIds fails and keeps the previous set (15-link.md › Handle).
33. Hold: a peer is connected while it has a QUIC connection, and held while it is connected, while a local dial for it runs, or for `PEER_GRACE` = 5 s after its first session. At most 16 untrusted peers per source and 256 node-wide are in grace; trusted peers are exempt. A new peer over a grace cap gets no grace: it is unheld from the start (rule 34). A held peer is never evicted. A QUIC connection counts from its first packet, dialed or inbound, until quinn-proto drained it: its close and reset still name the peer's `PeerAddr`, so that address never names another node meanwhile. Check: `the_link_holds_a_peer_from_the_first_packet_until_quinn_drains`.
34. Unheld peers: at most 1,024. A new peer that is not held from birth (by grace or a dial, rule 33) and finds the cap full evicts from the source with the most unheld peers, least recently active first; a held newcomer evicts no one. So a source evicts another source's peer only when that one holds more. This eviction does not spare trusted NodeIds: an unheld trusted peer of the chosen source, which may be the newcomer's own, can go. Only when the pool has no free `PeerAddr` does an untrusted newcomer evict untrusted peers alone, since a trusted one would free no address it may take (rule 32). When a confirmation finds no free `PeerAddr` after that (for an untrusted NodeId: none outside the reserve), the session is refused: the responder discards it with no peer, so the initiator's next `DATA` gets `UNKNOWN_INDEX` and its retries end by rule 29; a local dial fails with `transport.unreachable`.
35. A new session for a known NodeId updates that peer: same `PeerAddr`. So a new port, a new network or a restart of the peer maps to the same peer, and QUIC never sees it.
36. Unheld peers get no pings and no rekeys: no traffic flows to a peer the node is not connected to.
37. Paths: a relay path is the relay registration a session's handshake ran through; a peer may hold one per relay. A direct path comes from a handshake on that address, or from a `PONG` that answered our `PING` to one of the peer's candidates (13-path-control.md, rule 31). An authenticated `PING` from a new address of a connected peer (NAT rebinding) gets its `PONG` and one `PING` back; that address becomes a path on its `PONG`.
38. Punching runs only for connected peers: a QUIC connection the host keeps, never a grace or dial hold. Rates and volume: 13-path-control.md, rules 28–30.

## Admission

39. A raw QUIC datagram is taken only from a path of a peer with a confirmed session; on a relay path only from a relay that is a path of that `src`. Others are dropped with no reply.
40. Raw `RESP`, `COOKIE_REPLY`, `DATA` and `UNKNOWN_INDEX` are taken from any source and checked by rules 13–23. A raw `INIT` is answered in direct-only mode from any source. In relay mode only on a path or a candidate of a connected peer (owner decision, 15-link.md, open question 3); a restart on a punched path recovers through the relay path (rule 23).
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
50. Failure codes: a relay id mismatch gives `relay.id_mismatch`; anything else at the budget gives `transport.unreachable`. A key other than the contact's at `host:port` fails `mac1` there, so it looks unreachable (owner decision, 15-link.md, open question 9).

## Exposure

- The `INIT`'s static key and NodeId are encrypted to the responder, so only the target learns the dialer's identity. A relay sees the dialer's NodeId only in a `REGISTER`, which goes only to an address that answered as a relay. `CANDIDATES` is encrypted, so a relay no longer sees LAN addresses (13-path-control.md › Limitations 7).
- `mac1` lets anyone who knows a NodeId learn whether that node answers at an address: any such sender can complete a handshake with its own key, as Noise_IK allows. The node authorizes after `accept`, as before.
- `tag` is fresh per `INIT` and random for an untrusted pair, so an observer can neither link two handshakes by it nor tell a trusted pair from another.
- Key compromise impersonation: whoever holds a node's static secret can pass the link handshake to it as any initiator (Noise_IK message 1). TLS on top still requires the initiator's own ed25519 signature, so no QUIC connection opens.

## Restarts

51. A restarted node first registers at its home relay; the relay drops `SEND` to it until then (Relay rule 12). Then a surviving peer's next `PING` (within one `TICK`) gets `UNKNOWN_INDEX`, the surviving side sends an `INIT` (rule 23), and the completed handshake pokes its connections (rule 27). The poke meets no connection at the restarted node, whose stateless reset goes back through the link.
52. Bound, whichever side restarted and for every surviving peer: within `TICK` plus 3 deck–worker RTTs after the restarted node's `REG_OK`. A restarted dialer also redials, which ends the same way.

## Inbound QUIC

53. A session admits QUIC (rule 39), but the inbound connections a peer may open are capped, with a share reserved for trusted NodeIds, and an unfinished one is closed at a deadline: 12-node.md, rule 25.

## Future wire changes

- The `REGISTER` signature covers `relay_id`, `nonce`, `ts` and `cookie` with no context prefix (01-transport.md). `CANDIDATES` signs under `lattice/1 candidates`. A prefix for `REGISTER` changes the wire for relays and clients at once, so it waits for the next wire version.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Module: `lattice-link`, two-`LinkCore` harness unless named.

1. No peer, `PeerAddr` or path before key confirmation (rules 19–20, 32). Check: `no_peer_addr_before_confirmation`.
2. A message without a valid `mac1` costs one keyed hash and no state; under load, an `INIT` without `mac2` costs no Diffie-Hellman, and any `INIT` costs at most 4 `tag` hashes, 1 on a relay path (rules 13–15). Check: proptest `a_spoofed_flood_costs_no_diffie_hellman`.
3. A trusted pair handshakes during a flood of proven and open `INIT`s from one relay; a NodeId the host does not trust never uses the trusted share; a replayed `tag` falls through to the proven share; a random `tag` never takes the trusted share (rules 11, 14, 17). Check: `a_trusted_peer_reconnects_through_a_flooded_relay`, `an_untrusted_key_never_takes_the_trusted_share`, `a_replayed_tag_falls_through_to_the_proven_share`, `a_tag_check_tries_only_the_sources_keys`; proptest `first_contact_gets_its_fair_share`.
4. A replayed `INIT` or `DATA` opens nothing and moves no path; a backward clock step blocks no handshake (rules 18, 21). Check: `a_replayed_init_opens_nothing`, `a_replayed_data_moves_no_path`, `a_clock_step_back_still_handshakes`.
5. Torsion aliases (`A + T`), non-canonical encodings, small-order points and all-zero Diffie-Hellman results are refused; `−A` never gets a second peer while `A`'s lives (rules 4–5). Check: `a_torsion_alias_is_refused`, `a_non_canonical_node_id_is_refused`, `a_low_order_ephemeral_aborts`, `a_negated_node_id_never_shares_a_peer`.
6. No reply is bigger than its request (§ Wire). Check: `no_link_reply_is_bigger_than_its_request`.
7. Held peers are never evicted; a source evicts another's unheld peer only when that one holds more (rules 33–34). Check: `a_dial_in_progress_is_never_evicted`, `one_source_cannot_evict_another_sources_peers`, proptest over relay and address sources.
8. `PeerAddr`s never run out while peers are evicted, none is reused while a connection names it, a trusted NodeId always finds one, and a full pool refuses the session with no peer (rules 32–34). Check: proptest `peer_addrs_recycle_only_when_unnamed`; `a_trusted_peer_gets_a_reserved_peer_addr`, `an_untrusted_peer_frees_the_reserve`, `a_full_pool_refuses_the_session`, `trust_over_the_cap_keeps_the_old_set`.
9. A known NodeId keeps its `PeerAddr` across a new port and a new session (rule 35). Check: `a_new_port_maps_to_the_same_peer`.
10. `UNKNOWN_INDEX` never removes a session or a peer (rule 23). Check: `unknown_index_only_starts_a_handshake`.
11. Every retransmit ends: a dial at `DIAL_BUDGET`, a re-handshake when the peer is no longer held, at the latest at QUIC's idle timeout (rules 28–30). Check: `a_lost_resp_is_retried_from_the_init_until_the_budget`.
12. A completed handshake pokes the peer's connections on both sides (rule 27). Check (`lattice-quic`): `a_new_session_pokes_both_sides`.
13. A restart of either side resets every surviving peer's old connection within `TICK` plus 3 RTTs after its `REG_OK`, also on a punched direct path in relay mode (rules 23, 51–52). Check (`lattice-quic`): `a_restarted_acceptor_resets_two_decks`, `a_restarted_dialer_resets_the_old_connection`; with D64 step 7, `a_restart_on_a_punched_path_recovers_through_the_relay`. End to end: `a_paired_instance_survives_a_latticed_restart_over_the_relay` (`lattice-deck-core`).
14. Dial flow (specs/02-connectivity.md, rule 19b): no QUIC before a session; a signed `REGISTER` only after a matching `COOKIE`; a `RESP` at a pinned `host:port` reports the pin wrong (rules 43–48). Check: `no_quic_before_a_session`, `no_register_before_a_cookie`, `a_direct_answer_at_a_pinned_host_reports_the_pin_wrong`; `latticed` (step 6): `the_pin_follows_the_host_until_a_direct_win`.
15. Punching only for connected peers, within 13-path-control.md, rule 30's volume. Check: `a_grace_peer_never_punches`, proptest `punch_volume_stays_bounded`.
16. An outage across the rekey moment recovers on the old keys (rules 24–25; S13). Check (`lattice-quic`): `an_outage_across_the_rekey_keeps_the_session`.
17. An `INIT` whose `static` is not the image of its NodeId is dropped before any peer state; `accept` yields the NodeId whose key ran the handshake (rule 7). Check: `an_init_whose_static_is_not_its_node_id_is_dropped`.
18. Crossing handshakes converge on one session on both sides (rule 21). Check: `crossing_inits_converge_on_one_session`; proptest over arrival orders.
19. No session sends past `REJECT_AFTER_MAX`, even while `INIT`s are dropped and records flow; the held peer re-handshakes until a session confirms or its connection idles out (rules 25, 29). Check: `a_session_stops_sending_at_its_hard_age`, `a_hard_aged_peer_rehandshakes_until_its_connection_idles_out`.
