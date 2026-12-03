# 01 — Transport (L1)

Status: draft
Owns: how two nodes connect, the relay wire format, path selection, channel layout.

## Summary

Two parts, both our own code on UDP:

- **P2P transport**: one UDP socket per node. Connect via the relay first, then hole-punch to a direct path (D63).
Crates (D64; [15-link.md](15-link.md)): `lattice-link` is the P2P transport. It authenticates each peer by a Noise_IK handshake on its node key (16-link-handshake.md) and gives QUIC a datagram API by peer. `lattice-quic` is the stream transport above it and names no relay or path. Until D64 lands, both live in `lattice-quic`.

- **Stream transport**: upstream `quinn` over the P2P transport. Streams, datagrams, TLS 1.3 with ed25519 raw public keys (RFC 7250).

The relay forwards opaque QUIC packets. It never decrypts and never decides who may connect.

Why not iroh: its relay path is TCP (HTTPS/WebSocket). We want UDP end to end and full control of each layer.

## Stack

| Concern | Choice |
|---|---|
| Runtime | `tokio` |
| QUIC | `quinn-proto` 0.11.19 inside the sans-IO `Node`, run by one owner task per node (D56; [12-node.md](12-node.md)). Relay and direct mode run on it since M2.14(c); the `quinn` async crate is gone. Unpatched from crates.io; a busy sender recovers by the PTO warp (D61) |
| TLS | `rustls`, raw public keys |
| Keys | `ed25519-dalek` |
| Port mapping (optional) | `portmapper` (UPnP / NAT-PMP / PCP) |

## Paths

QUIC sees one stable virtual peer address per NodeId. The node picks the real path under it.

1. One UDP socket carries relay traffic, direct traffic, and peer pings (demuxed by first byte). QUIC bit greasing (RFC 9287) is off, so a peer never clears the QUIC bit of a packet to us and the first byte always tells QUIC from a relay message.
2. Outgoing QUIC packet → the current path: raw to a direct address, or wrapped in `SEND` to the relay.
3. Incoming `RECV` or direct packets are handed to quinn as coming from the virtual address. A direct packet maps to a peer by its candidates and direct paths (13-path-control.md, rule 34).
4. Path rules (D58; [13-path-control.md](13-path-control.md)):
   - Every path of a peer is pinged every 1 s. A path is alive from its first `PEER_PONG` and dead after 2 missed pings.
   - The pure `select` fails over when the current path dies, and upgrades after 2 better rounds; relay and direct are entries in one list (13-path-control.md › Selector).
   - A punched direct path comes only from a candidate list the peer's node key signed (13-path-control.md, rules 32–34; D63).
   - The home relay registration and its keepalive never stop, until a relay id error (Relay rules 26–28). Extra registrations end as Connect sequence step 7 says.
5. **No duplicate window**: each packet goes on one path only: the one `select` returned.
6. **No path reset**: a switch never calls `Connection::path_changed`. It pokes the connection instead (12-node.md, rules 13–14).
7. **MTU**: quinn's UDP payload is fixed at 1200 bytes, with PMTUD off. A packet plus the 41-byte `SEND` header is 1241 bytes, so it fits the relay path. PMTUD cannot see path changes.
8. **Virtual address**: each peer gets one in `240.0.0.0/4` (RFC 1112 class E, never routed), port 1. The n-th peer the socket meets gets `240.0.0.0 + n`: `240.0.0.1`, then `240.0.0.2`, in order. An address is never reused: a peer keeps it for the life of the socket. Amended by D64: the link takes it at key confirmation from a pool of 4,096 and recycles it once nothing names it (16-link-handshake.md, rule 32). It lives only inside the socket and never goes on the wire.
9. One socket maps at most 4,096 peers (proposed): a `RECV` can name any NodeId. A peer with no free address is dropped, and dialing it fails with `transport.unreachable`. On an IPv6 socket quinn sees each virtual address in its v4-mapped form.
10. Amended by D64 (15-link.md, rules 15–17; 16-link-handshake.md › Admission): QUIC is taken only from a path of a peer with a link session, as from its `PeerAddr`; it may open a connection, and endpoint answers go back through the link. The text below holds until then. A datagram that is neither a relay message from a relay the node holds or is attempting a registration at, nor QUIC from a known direct address, is dropped. The relay probe of the dial rule runs on this socket too (D56; 12-node.md, rule 8). A `COOKIE` that answers it is admitted only from the probed `ip:port`, with the nonce of one of its probes (Relay rule 29; specs/02-connectivity.md, rule 19a). Once the relay wins, the registration there is admitted as one being attempted. In relay mode QUIC is taken only from a virtual address, from the address of the node's own direct dial, or from a direct path address of a tracked peer, mapped to that peer's virtual address (12-node.md, rule 11a). A raw replay of a relayed packet from elsewhere reaches no connection. Direct-only mode accepts a new connection from any address. Servers allow no connection migration (`ServerConfig::migration(false)`; D3): quinn-proto sees only virtual addresses, so a path switch is no migration.

11. A send error is packet loss: it never reaches quinn (10-netcore.md, rule 17; 12-node.md, rule 7).

Known cost: quinn does not know the path changed. One quinn-proto RTT estimator and congestion controller span every path, so a switch may cause a few spurious retransmits. Input sent between a failure and the switch (2–3 s) is retransmitted, not lost. Acceptable for terminal traffic.

Upgrade path: `noq` (quinn fork with QUIC multipath, per-path congestion control) behind the same `Transport` trait, if switch hiccups matter in practice.

## Relay wire format (UDP)

The first byte demultiplexes. `0x00–0x2F` = relay message. `0x30–0x3F` = peer control, sent raw on a direct path or as a `SEND`/`RECV` payload; a relay never sends it. QUIC packets always set `0x40` or `0x80` (RFC 7983 trick).

The peer control range changes the first-byte split of the `lattice-relay-proto` codec, which read all of `0x00–0x3F` as relay before M2.16. The relay binary does not change: it forwards `SEND` payloads unread and drops a raw `0x30–0x3F` datagram (rule 5).

```
REGISTER   [0x01][node_id 32][nonce 16][ts 8][sig 64][cookie 16]   sig = ed25519(relay_id || nonce || ts || cookie)
REG_OK     [0x02][token 8][observed addr 18][ttl 2][nonce 16]   nonce echoes the REGISTER
KEEPALIVE  [0x03][token 8][pad 10]                      pad is zero; as long as PONG
PONG       [0x04][observed addr 18]                      detects NAT rebinding
COOKIE     [0x05][cookie 16][nonce 16][relay_id 32]          answers a REGISTER without a valid cookie
SEND       [0x10][token 8][dst node_id 32][QUIC packet or peer control]
RECV       [0x11][src node_id 32][QUIC packet or peer control]
PEER_PING  [0x30][t 8]                                  peer control, 13-path-control.md
PEER_PONG  [0x31][t 8]                                  peer control; t echoes the PEER_PING
CANDIDATES [0x04][seq 8][n 1][addr 18 × n]   session record of the link from D64 step 7 (M2.5); signed 0x32 never sent (D63, amended)
INIT       [0x33] ... 185 bytes                         link handshake (D64; 16-link-handshake.md › Wire)
RESP       [0x34] ... 89 bytes                          link handshake
DATA       [0x35][receiver 4][counter 8][record + 16]   link session record: PING, PONG, CANDIDATES, CONFIRM
COOKIE_REPLY [0x36] ... 61 bytes                        link handshake under load
UNKNOWN_INDEX [0x37][receiver 4]                        asks for a new link handshake
```

Fields:

| Field | Encoding |
|---|---|
| Integers (`ts`, `ttl`, port) | Big-endian |
| `ts` | Seconds since the UNIX epoch, node wall clock |
| `ttl` | Seconds the registration lives without a keepalive |
| `observed addr` | 16-byte IPv6 address (IPv4 as v4-mapped `::ffff:a.b.c.d`), then a 2-byte port |
| `addr` (`CANDIDATES`) | As `observed addr`. At most 8; port 0, unspecified, multicast and IPv4 broadcast IPs refuse the whole message. `sig` and `seq`: 13-path-control.md, rules 27, 32–33 |
| `pad` | Zero bytes on send. The relay ignores their value, not their length |
| `relay_id` | The relay's ed25519 public key, 32 bytes (rule 24) |

Bytes after the fixed fields of a fixed-size message are ignored. Later versions may append fields there.

Rules:

1. Relay table: `token → (node_id, src addr, expiry)`.
2. `SEND` is accepted only from the source address bound to its token. Blocks spoofed `SEND`s; rule 23 blocks reflection.
3. Keepalive every 25 s. Many home NATs drop UDP mappings after ~30 s.
4. Rate limits on `SEND` attach to tokens. Not needed in v1. `REGISTER` is rate-limited per source (rule 20).
5. Unknown message types are dropped silently.
6. `REGISTER` is fresh when `|relay wall clock - ts| <= 30 s`. A stale one is dropped.
7. Replay guard, per node: the relay keeps the highest accepted `ts` of each `node_id` and the nonces accepted at that `ts`, at most 4. A `REGISTER` passes only with a higher `ts`, or the same `ts` and a new nonce. The entry is dropped once its `ts` is stale, and a replay of it is then stale too. Blocks a replayed `REGISTER` from stealing the binding. Both checks use one clock, so a clock step never reopens a replay. One key holds one entry, however fast it registers.
8. The relay tracks at most 131,072 nodes (proposed), counting registrations and replay entries. When full, a `REGISTER` from an unknown node is dropped; known nodes still re-register.
9. A valid `REGISTER` gets a fresh random token. It replaces the node's previous token and address.
10. Default registration `ttl` = 90 s. It survives 2 lost keepalives (3 x 25 s = 75 s).
11. A `KEEPALIVE` from the bound address extends the registration by `ttl` and gets a `PONG`. A `KEEPALIVE` with a live token from another address gets a `PONG` with that address. It neither extends nor moves the binding. A `KEEPALIVE` shorter than 19 bytes, the size of a `PONG`, is dropped (rule 23).
12. `SEND` to a node with no live registration is dropped.
13. The client re-registers when it heard no `REG_OK` or `PONG` for 60 s. Unregistered or suspect, it sends a `REGISTER` at once, then after waits of 1, 2 and 4 s, then every 5 s, until a `REG_OK` (`REGISTER_FAST` doubling up to `REGISTER_RETRY`). A network change, a wake, a local send failure, or a dead relay path make it suspect at once and restart the waits (10-netcore.md, rules 9, 11, 13, 14, 18). Each `RelayClient` owns this one timer.
14. No relay message coordinates hole punching (D63). `PUNCH_REQ` (`0x20`) and `PUNCH_GO` (`0x21`) are dropped with the punch nonce: peers swap signed candidate lists end to end in `CANDIDATES`, inside `SEND`/`RECV`. Types `0x20` and `0x21` stay unassigned; the codec reads them as unknown types, which are dropped (rule 5).
15. The client accepts a `REG_OK` only when its nonce matches one of the last 2 `REGISTER`s it sent (10-netcore.md, rule 13). The older one installs its token but keeps the retries; only the newer one ends them and replaces the token. So a lost newer `REG_OK` costs at most one retry wait, never a token bound to an old address. A spoofed `REG_OK`, or one for an older `REGISTER`, cannot plant a dead token.
16. A `PONG` with a new observed address means a NAT rebinding. The client is suspect (rule 13), unless it retries already. It keeps its token until the matching `REG_OK`. A spoofed `PONG` then costs a few `REGISTER`s, never the registration.
17. The relay checks the cookie, the rate limit and the replay guard before the signature. A flood costs no signature checks. The signature covers the cookie, so a `REGISTER` with a swapped cookie fails it. An on-path attacker cannot move a node's binding to its own address by putting its own cookie into the node's `REGISTER`.
18. Cookie (return routability): a `REGISTER` whose cookie is not valid for its source address gets a `COOKIE` and changes nothing. A sender with a spoofed address never sees the cookie, so it never creates relay state.
19. Cookie = first 16 bytes of `blake3::keyed_hash(secret, bucket || ip 16 || port 2)`. `bucket` = `unix_secs / 30`, 8 bytes big-endian. `ip` is the v4-mapped IPv6 form. A cookie is valid in its bucket and the next one. All-zero means no cookie. Each relay process draws a random 32-byte secret at start.
20. Rate limit, after a valid cookie: each source (an IPv4 address or an IPv6 /48) gets at most 10 `REGISTER` per second, burst 20 (proposed). One limiter, keyed by /48: a site cannot multiply its budget, or the relay's signature checks, by rotating its /64s. Excess is dropped, and a refusal writes no state. A v4-mapped IPv6 address is its IPv4 source. The relay tracks at most 65,536 sources (proposed). When it is full, a new source evicts the least recently used one. So holding many buckets never locks a new source out. Nodes behind one IPv4 address (carrier-grade NAT) share its budget. TBD: does the relay need a per-node tier for carrier-grade NAT?
21. `COOKIE` is 65 bytes, smaller than the 137-byte `REGISTER`, so it cannot amplify. It echoes the `REGISTER` nonce. A relay from before rule 24 sends 33 bytes, without `relay_id`.
22. The client keeps the cookie of a `COOKIE` whose nonce matches its last `REGISTER`, and sends a `REGISTER` with it at once. This holds registered or not. It reuses the cookie until the relay sends a new one. A late, duplicate or spoofed `COOKIE` is ignored.
23. No relay reply is bigger than the request that caused it: `COOKIE` 65 and `REG_OK` 45 answer a 137-byte `REGISTER`, and `PONG` 19 answers a 19-byte `KEEPALIVE`. A spoofed source never gets more bytes than the sender spent.

Rules 24–28 are implemented (M2.8): `lattice-relay-proto` (`RelayClient`, `RelayEngine`) and `lattice-quic`. Rule 29 is implemented (M2.13): `lattice-relay-proto` (`encode_probe`, `probe_answer`) and `lattice-quic`.

24. Relay id pin (D50): `COOKIE` carries the relay's id, appended after the fixed fields. `relay_id` is present only when the body after the type byte is at least 64 bytes (65 bytes in total). A shorter `COOKIE` (33 to 64 bytes) has no id; bytes past the fixed fields are then ignored. The client reads the id only from a `COOKIE` whose nonce matches its last `REGISTER` (rule 22).
25. A client with no expected id for the relay signs over an all-zero `relay_id` and always sends an all-zero cookie. So the relay answers `COOKIE` before it checks the signature (rule 17). A re-pin clears the expected id and the cached cookie of that relay.
26. The client compares the id in a `COOKIE` with its expected id: the host's pin for that relay `host:port`, which the host passes in (D54). No expected id: it pins this one (specs/02-connectivity.md, rule 21). A `COOKIE` with no id and no expected id: `relay.no_id`. A `COOKIE` with no id to a client with an expected id is used as in rule 22 (proposed: a relay from before rule 24).
27. The client signs every `REGISTER` after the pin over the expected id. The relay drops a `REGISTER` signed over another id (rule 17).
28. A `COOKIE` with another id is treated as spoofed: the client ignores it, keeps its cookie, and keeps retrying (rule 13). After a mismatched `COOKIE` the client sends the next `REGISTER` at once, without the 5 s wait, so `ID_MISMATCH_LIMIT` attempts fit inside the 5 s connect budget (Connect sequence step 3). Only after `ID_MISMATCH_LIMIT` = 3 (proposed) consecutive `REGISTER` attempts that bring only mismatched ids and no `REG_OK` does it stop and report `relay.id_changed`, or `relay.id_mismatch` for a peer's relay. A `REG_OK` resets the count.
29. Relay probe (specs/02-connectivity.md, rule 19a): a `REGISTER` with all-zero `node_id`, `sig` and `cookie`, a fresh nonce, and the wall clock `ts`. It tells whether `host:port` is a relay and names no node. The relay checks freshness, then the cookie, and the all-zero cookie gets a `COOKIE` with its id (rules 18 and 24). Neither field is read, and no relay state is made. A QUIC endpoint drops the probe by its first byte. The probe is 137 bytes and its `COOKIE` 65, so rule 23 holds.
30. Relay RTT and last answer (specs/02-connectivity.md, rules 25, 26; proposed). The client keeps the time of its last `KEEPALIVE`. The next `PONG` gives an RTT sample: the time between them. A `PONG` later than `RTT_SAMPLE_MAX` = 5 s gives none. The client keeps the latest sample, and the time of the last `PONG` or accepted `REG_OK` (`last_ack`). A `KEEPALIVE` sent on demand (`Test relay`, specs/02-connectivity.md, rule 28) counts as any other and leaves the 25 s schedule unchanged.

## Relay invariants

Checks per [.rules/verification.md](../../.rules/verification.md).

1. `decode` never panics on any bytes. Check: proptest `decode_never_panics`, fuzz target `relay_decode`.
2. First byte `0x00–0x2F` is a relay message, `0x30–0x3F` peer control, anything else non-empty is QUIC (D58). Check: test `relay_and_quic_split_on_first_byte`.
3. `decode(encode(m)) == m` for every message. Check: proptest `every_message_roundtrips`.
4. `SEND` is forwarded only from the address bound to a live token. Check: tests `send_accepted_only_from_the_tokens_bound_address`, `expired_token_is_refused`, `send_from_another_address_is_dropped`. Kani planned once stable.
5. A replayed or stale `REGISTER` changes nothing, even with a swapped cookie. Check: tests `replayed_register_is_dropped`, `stale_register_is_dropped`, `a_replay_after_a_wall_clock_step_back_is_dropped`, `an_older_ts_is_a_replay_even_with_a_new_nonce`, `a_swapped_cookie_breaks_the_signature`.
6. Every message has the exact byte layout above. Check: test `every_message_has_its_spec_layout`.
7. A `REGISTER` without a valid cookie for its source creates no relay state. Check: tests `register_without_a_valid_cookie_gets_one_and_changes_nothing`, `a_cookie_is_bound_to_its_address_and_two_buckets`, known-answer test `the_cookie_matches_the_rule_19_vector`.
8. A flood from one key or one source never blocks another node from registering. Check: tests `a_register_flood_from_one_key_never_blocks_another_node`, `a_flooding_source_is_rate_limited`, `a_source_over_its_rate_gets_no_reg_ok`, `an_ipv6_slash_48_is_one_source`, `a_full_source_table_evicts_the_idle_most_source`, `a_refused_register_creates_no_source_state`.
9. No relay reply is bigger than its request (rule 23). Check: tests `no_reply_is_bigger_than_its_request`, `a_short_keepalive_gets_no_pong`.
10. A client never sends a valid `REGISTER` for a relay id other than its expected id, and never adopts an id from a `COOKIE` whose nonce does not match (rules 24–28; D54). Check: tests `a_peer_relay_cookie_against_the_pin_is_a_mismatch`, `a_cookie_without_an_id_and_no_pin_is_refused`, `a_stale_cookie_never_sets_the_pin`, `a_client_without_an_id_sends_an_all_zero_cookie`, `a_dial_through_a_relay_with_another_id_fails_with_relay_id_mismatch` (`lattice-quic`); the link's dial flow since D64 step 6: `a_cookie_with_another_id_sends_no_register`, `a_learned_id_needs_a_session_through_that_relay`, `a_relay_without_an_id_fails_unreachable` (`lattice-link`); the worker's pins: `an_opened_dial_sets_or_drops_the_pin`, `the_pin_follows_the_host_until_a_direct_win` (`latticed`). Uncovered since D64 step 6: a re-pin clearing the cached cookie (rule 25) and a held registration under another id refusing the dial (`Regs::acquire`). TBD: `LinkCore` tests.
11. `COOKIE` decodes with `relay_id` exactly when it is 65 bytes or longer; 33 to 64 bytes decode without it; fewer than 33 bytes fails with `CodecError::Truncated`. Check: proptest `every_message_roundtrips` with and without `relay_id`; test `cookie_lengths_33_34_64_65_decode_as_specified`; fuzz target `relay_decode`. TBD: where do the seeds of those lengths live, given that `fuzz/corpus/` is not checked in?
12. A single mismatched `COOKIE` never stops registration; only `ID_MISMATCH_LIMIT` consecutive mismatched attempts with no `REG_OK` do (rule 28). Check: proptest `a_single_mismatched_cookie_never_stops_registration`; test `three_mismatched_attempts_report_id_changed`.
13. A relay probe carries no node identity: `node_id`, `sig` and `cookie` are all zero, and a relay answers it with a `COOKIE` carrying its id (rule 29). Check: test `a_probe_carries_no_node_identity`.

## Path invariants

1. Liveness, failover, upgrade and the RTT follow 13-path-control.md. Check: its Invariants (D58).
2. Removed with D58: the 2 s direct silence fallback.
3. Removed with D58: the duplicate window.
4. A relay datagram is accepted only from a relay the node holds or is attempting a registration at (Paths rule 10). Check: `a_cookie_from_another_address_is_dropped` (`lattice-link`) covers the `COOKIE`. A `RECV` from an unregistered relay is uncovered since D64 step 6. TBD: a `LinkCore` test.
5. A reply to a peer on a relay path goes through the relay that delivered that peer's last `RECV` (Connect sequence step 6). Check: `quic_to_a_relay_peer_goes_through_its_relay` (`lattice-quic`), `a_replayed_data_moves_no_path` (`lattice-link`). The choice between two relays of one peer is uncovered since D64 step 6. TBD: a `LinkCore` test.
6. An extra registration is kept while a dial or a peer path uses it. The client then drops it, and the relay's token expires within `ttl` (16-link-handshake.md, rule 47). The home registration never ends, until a relay id error (Relay rules 26–28; step 7). Check: `peers_on_different_home_relays_connect`; the end is uncovered since D64 step 6; the relay side is Relay invariant 4 (`expired_token_is_refused`). Planned: a simulation test that the extra registration ends within `ttl` of its last close.
7. Dial rule (specs/02-connectivity.md, rule 19a). Superseded by D64: the race and these tests went in 15-link.md › Steps, step 6; the dial flow tests of 16-link-handshake.md replace them. The end-to-end tests below still run, on `LinkHandle::reach`. Check, one test per branch (`lattice-quic`):
   - The own home relay is dialed through the home registration, with no probe: `a_home_relay_is_dialed_without_a_race`.
   - A relay's `COOKIE` wins; the dial goes through it and returns the id for the pin: `a_peer_relay_dial_pins_on_first_contact`.
   - A node's handshake wins at once, with no probe wait: `a_direct_node_wins_the_race_at_once`.
   - A direct win ignores a relay pin for that `host:port` and reports a direct path, so the host drops the pin: `a_direct_win_ignores_a_relay_pin`.
   - A `COOKIE` from another source, or with another nonce, is dropped: `a_cookie_from_another_address_is_dropped`.
   - A relay that answers only a later probe still wins: `a_relay_that_answers_a_later_probe_wins`.
   - Neither leg within `DIAL_BUDGET` fails with `transport.unreachable`: `a_silent_address_fails_unreachable_at_the_budget`.
   - A relay leg that never registers fails and returns no id: `a_failed_relay_dial_learns_no_pin`.
   - End to end: `a_relay_worker_pairs_with_a_relay_deck_on_another_relay_and_links`, `a_relay_worker_pairs_with_a_relay_deck_on_the_same_relay_and_links` (`lattice-deck`); `a_terminal_runs_over_the_relay`, `a_paired_instance_survives_a_latticed_restart_over_the_relay` (`lattice-deck-core`).
8. A punched direct path comes only from a candidate list the peer sent (amended by D64: a session record, not a signed list; 13-path-control.md, rule 32); losing it falls back to the relay on the same connection. Check: 13-path-control.md, invariants 7–10.

## NetCore (fast recovery)

Every connection decision of a node lives in `NetCore`, a sans-IO module of `lattice-link` (D55; moved out of `lattice-quic` in D64 step 1). It owns the `RelayClient`s and the peer routes. The node's owner task (D56) feeds it four events (`Recv`, `Tick`, `NetworkChanged`, `SendFailed`) and executes two actions (`Send`, `Status`).

- A network change or a wake makes every registration suspect: the node re-registers at once.
- Every second the node pings each peer on each path (D58; [13-path-control.md](13-path-control.md)). A peer whose paths all missed 2 pings is stalled, and a dead relay path re-registers at once.
- One sans-IO `Node` per node holds `NetCore`, the `quinn-proto` endpoint and connections; one owner task runs it on one UDP socket; nothing takes a lock (D56; [12-node.md](12-node.md)).
- quinn-proto stays path-blind. When a suspect round ends, a path switches (M2.5), or a stall heals, the owner calls `Connection::ping()` on the peer's connections, so lost packets go out again at once.
- QUIC keep-alive 5 s; idle timeout `SURVIVE_OUTAGE` = 120 s; stateless reset key derived from the node key (all proposed).

Design, rules, timers and invariants: [10-netcore.md](10-netcore.md). Scenarios with their TTR: [11-recovery-scenarios.md](11-recovery-scenarios.md).

## Connect sequence

Per-node home relay, dial via the target's relay (D49), one address form (D54). Steps 1–3 and 6–8 are implemented in `lattice-quic` (M2.8), for a node with a home relay. A host hands a peer's relay to the transport with `QuicTransport::dial_at` (`add_peer_relay` is gone since D64 step 5; `LinkHandle::reach` replaces both in step 6). User-visible rules: [specs/02-connectivity.md](../specs/02-connectivity.md) › Relay.

D64 replaces this paragraph: `lattice-link` sends a contact one flight of an anonymous relay probe and a Noise_IK `INIT`, and QUIC opens only over the link peer (16-link-handshake.md › Dial flow). Until then: `QuicTransport::dial_at` runs both legs of the dial rule race on the node's one socket and cancels the loser (specs/02-connectivity.md, rule 19a; D56; 12-node.md, rule 7). A relay target is registered at as an extra registration, or through the home registration when `host:port` is the home relay. A direct target gets QUIC from the same socket. `latticed` and the deck dial contacts only through it. M2.13 shipped the race with a separate transport per dial for the other path kind; M2.14(c) removed it.

1. Every node registers with its own home relay on start and keeps that registration alive. Relay `none`: no home registration; the node is reached at `ip:port`. `none` governs only the home relay: a node with `none` may still register at a peer's relay to dial it (step 3).
2. The dialer learns the target's contact `udp://<node id>@host:port` (specs/01-pairing.md › Contact) from pairing (`deck/workers`, specs/01-pairing.md) or the user Doc (M2.6). The dial rule races a relay probe against a direct QUIC Initial (specs/02-connectivity.md, rule 19a). Steps 3–7 hold when the relay wins; when the node wins, the dialer keeps its direct connection.
3. The dialer registers at the target's relay, unless it is registered there already. It registers with its pin for that canonical `host:port`, else pins on first contact (Relay rules 25–28; D54). The host keeps the pins and passes the one for the contact to `dial_at`; the transport keeps none. It then sends QUIC Initial via `SEND`. Traffic flows on the relay at once. `connect` waits at most 5 s for the registration, then fails. A dial by the dial rule counts these 5 s (`DIAL_BUDGET`) from the start of its race: the race, the registration and the handshake share them. Failure precedence: any relay id mismatch seen during the attempt gives `relay.id_mismatch`; otherwise `transport.unreachable`.
4. Once the peer is connected over the link (D64; 16-link-handshake.md, rule 38), both sides send their candidates as `CANDIDATES` session records, and both send `PEER_PING`s to each other's candidates every `PUNCH_INTERVAL` = 100 ms for `PUNCH_BUDGET` = 5 s (13-path-control.md, rules 26–31; proposed).
5. A node takes a `CANDIDATES` only from the peer's link session, with a new `seq` (13-path-control.md, rule 32). A `PEER_PONG` from a candidate makes it a direct path entry; `select` upgrades to it after 2 better rounds (rules 21–22, 31). The relay stays registered as backup.
6. The target answers a peer through the relay that delivered that peer's `RECV`. Different home relays are normal.
7. A node holds one registration per relay it uses: its home relay, plus each target's relay. An extra registration lives while a connection through it is open (proposed). Then the node stops its keepalives and the relay expires it after `ttl`.
8. One registration per NodeId per relay. Only the process that holds a node key registers or dials with it: `latticed` on a worker, the deck GUI on a deck. The worker CLI hands pairing to `latticed` over its control socket (D53; specs/11-control-socket.md).

## Hole punching

Rules: [13-path-control.md](13-path-control.md) › Direct paths (D63). Candidates in M2.5: the relay-observed address of each registration and the LAN addresses (rule 26). Global IPv6 (dual stack) and a port-mapped address come later.

| Case | Result |
|---|---|
| Easy NAT ↔ easy NAT / no NAT | Direct |
| Same LAN | Direct, by the LAN candidate |
| Hard (symmetric) ↔ any | Stay on relay. No birthday probing (D63) |
| IPv6 both sides | Later: needs dual stack (deck sockets are IPv4) |

## Channel layout on one connection

One QUIC connection per peer pair.

| Channel | QUIC primitive | Content |
|---|---|---|
| control | bi stream #0 | `Hello`, subscriptions, actions (sync.md) |
| stream data | one bi stream per subscribed stream | `Snapshot`, `Change`, `Ack` |
| input | one bi stream per interactive process | keystrokes, resize, signals |
| blobs | bi stream per request | `BlobRequest` → chunks |
| fast state (v2) | datagrams | mosh-style screen diffs |

1. One stream per process. Loss in one session never stalls another.
2. Keystrokes always go on a reliable stream.
3. Terminal output v1 = reliable stream. v2 may add datagram screen-state mode.
4. `path()` exposes `direct · 18ms` / `relay · 64ms` to the UI.

## Transport trait (our boundary)

```rust
trait Transport {
    async fn connect(&self, peer: NodeId) -> Result<Conn>;
    async fn accept(&self) -> Result<(NodeId, Conn)>;
    fn local_id(&self) -> NodeId;
    async fn shutdown(&self);
    fn network_changed(&self); // added (D55)
}
trait Conn {
    async fn open_bi(&self) -> Result<(Send, Recv)>;
    async fn accept_bi(&self) -> Result<(Send, Recv)>;
    fn send_datagram(&self, b: Bytes) -> Result<()>;
    async fn recv_datagram(&self) -> Result<Bytes>;
    fn path(&self) -> PathInfo;
    fn close(&self, reason: CloseReason);
    async fn status_changed(&mut self) -> Result<LinkStatus>; // added (D55); runtime-agnostic
}
```

Callers' existing methods do not change; two are added: `Transport::network_changed` and `Conn::status_changed` (10-netcore.md › Contract). `lattice-transport` stays free of tokio; `lattice-quic` backs `status_changed` with a tokio `watch`.

Nothing above L1 imports `quinn` types. Hosts see no relay or path: only `LinkStatus` through `Conn` (D64).

1. Dropping a `Conn` does not close it: the transport keeps the connection for reuse (D4). A host ends one on purpose with `close(reason)`.
2. `close(CloseReason::Refused)` closes the connection at once with an application close code. Every stream the peer has on it fails with `transport.refused`. `close(CloseReason::Done)` closes it with the generic close code; the peer's streams fail with `transport.closed` (specs/01-pairing.md, rule 11).
3. `shutdown()` closes every open connection with the generic close code, then waits until each peer was told, at most `SHUTDOWN_WAIT` = 1 s (proposed). A connection closed before keeps its close code.
4. A process calls `shutdown()` before it exits. Without it, packets still queued are never sent: a peer misses a stream's finish or the close, and waits for its idle timeout. From M2.14 the drop of the last handle drains like `shutdown()` (12-node.md, rules 20, 22); an exit without either still loses them.
5. `status_changed` returns the connection's next `LinkStatus{path, healthy}`. `path` carries the RTT of the current path from peer pings: the minimum of its last 3 samples (13-path-control.md, rule 16). The first call on each handle returns the current value at once. Once the connection ended, it returns the connection's error (`transport.closed`, `transport.refused`, `transport.unreachable` after the idle timeout) on that call and every later one (10-netcore.md › Link, "connection ended"). On `Err` the connection is over: the caller stops polling it, since every later call returns `Err` at once.

## Mobile (iOS)

iOS kills background sockets. Decks reconnect and resume every stream by cursor (sync.md). Workers keep all state. Network changes and wake reach `NetCore` as `NetworkChanged` (10-netcore.md).

## Web (deferred)

Not in v1. Design kept open:

- The relay can add a WebTransport listener. The browser runs `quinn-proto` in WASM and tunnels QUIC packets over one length-framed WebTransport stream. The relay re-emits them as UDP. E2E holds.
- Not datagrams: WebTransport datagrams are < 1200 bytes; QUIC Initial needs ≥ 1200.
- Constraints to revisit: Safari ≥ 26.4 only; whoever serves the JS can steal keys.

## Risks

- **UDP blocked** (some corporate networks): no fallback in v1. TBD: add a TCP/WebSocket relay path later?
- Path switches are invisible to quinn: input waits 2–3 s for a failover, then retransmits (13-path-control.md › Limitations).
- A send error returned to quinn ends the connection driver. The socket must swallow it (10-netcore.md, bug FR1).
- Relay abuse (amplification, DoS): address-bound tokens now, rate limits later.
- Relay id pin is trust on first use: see [03-identity-security.md](03-identity-security.md) › Threat notes.
