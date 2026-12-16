# 13 — Path control: peer ping and path selector (L1)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: Accepted (D58, D63). All numbers are proposed.
Owns: the peer ping, path liveness and RTT, peer health, the path selector, and direct paths: candidates and punching (M2.5). Runs inside `LinkCore` in `lattice-link` ([15-link.md](15-link.md)), which replaced `NetCore` ([10-netcore.md](10-netcore.md)) in D64 step 6: the path list, `select`, candidates, the `seq` guard and punch rounds never live in `lattice-quic`. Replaces the QUIC-traffic stall check and the stall probes of D55, the earlier 01-transport.md › Paths rules 4–6, and the M2.4 `PathSelector` (deleted in ROADMAP M2.16).

## Summary

Each node keeps one QUIC connection per peer. quinn-proto stays path-blind on the peer's virtual address (D3).
Every second, one node tick pings every path of every connected peer: direct, and end to end through the relay. The ping is outside QUIC.
So a node knows each path's liveness and RTT while any path is alive.
A pure function picks the send path: failover when the current path dies, upgrade after 2 better rounds.
A direct path comes from hole punching: peers swap candidate lists as session records of the link (D63, amended by D64), and ping them.
Requirement (owner): a good path selected within 1–3 s of a change; latency known while some path is alive. A `stalled` link has no alive path, so it shows no RTT. This is a PoC design: compact code first.

## Options

QUIC migration (RFC 9000 §9) was rejected: PTO-driven, a cwnd and RTT reset, and a bigger fork.
Multipath QUIC (`noq`) or duplicating every packet was rejected for the PoC; `noq` stays the upgrade path (D3).
Chosen: one path at a time, picked by `NetCore` under QUIC from a 1 s peer ping.

## Wire

```
PEER_PING  [0x30][t 8]                    from D64 step 6: inner record PING of a session DATA
PEER_PONG  [0x31][t 8]     t echoes the PEER_PING; from D64 step 6: inner record PONG
```

The `PEER_` prefix keeps them apart from the relay `PONG` (`0x04`).

1. `t` = the node's random 64-bit base, drawn at start, plus `now` in µs, big-endian, wrapping. RTT = `now − (t − base)`.
2. Direct path: the bytes go raw in one UDP datagram. Relay path: they are the payload of `SEND`, and arrive as the payload of `RECV`.
3. A node answers a `PEER_PING` with a `PEER_PONG` on the same path: to the datagram's source, or by `SEND` to the `RECV`'s `src`. It answers only from addresses it would take QUIC from (01-transport.md, Paths rule 10), and from the candidates and direct paths of its tracked peers (rule 31).
4. `PEER_PONG` is as long as `PEER_PING`, so it cannot amplify (Relay rule 23).
5. A `PEER_PONG` counts only when its `t` equals the last `PEER_PING` `t` on that path. There is no nonce table. So a path with an RTT of 1 s or more never answers in time.
6. Demux: first byte `0x30` or `0x31` goes to `NetCore` (`0x32` is never sent, rule 27), raw or inside a `RECV` payload. The `lattice-relay-proto` codec reads `0x00–0x2F` as relay messages and `0x30–0x3F` as peer control (M2.16). The relay binary does not change: it forwards `SEND` payloads unread and drops a raw `0x30` (Relay rule 5). A direct connection is a direct path entry (10-netcore.md › Contract). Raw peer control from a source QUIC is not taken from is dropped.

## Tick and liveness

| Name | Value (proposed) | Meaning |
|---|---|---|
| `TICK` | 1 s | The one node timer. Pings every path; runs the relay timers |
| `MISSED_DEAD` | 2 | Missed pings that kill a path |
| `BETTER_ROUNDS` | 2 | Better rounds that switch |
| `MARGIN_ABS` | 10 ms | Upgrade margin |
| `MARGIN_DIV` | 5 | Upgrade margin: `rtt_cur / 5` |

State per path: `rtts[3]` (the last 3 samples), `missed: u8`, the last `PEER_PING` `t`, whether a sample came since the last tick (`fresh`), and `better: u8`.

7. Each tick, per path: if the last `PEER_PING` got no `PEER_PONG`, `missed += 1`. Then a new `PEER_PING` goes out. A young `PEER_PING` waits for the next tick (rule 13).
8. A `PEER_PONG` adds its RTT to `rtts` and sets `missed = 0`.
9. The path RTT is the minimum of its samples. There is no smoothing.
10. A path is **alive** when it has at least 1 sample and `missed < MISSED_DEAD`. It is **dead** when `missed ≥ MISSED_DEAD`. A path with no sample and `missed < MISSED_DEAD` is **new**.
11. Detection: a path dies 2–3 s after it fails, by the tick phase.
12. A send error is a lost packet (FR1): its `PEER_PING` counts as missed at the next tick, as on any path. A send-error storm shorter than 2 ticks never stalls.
13. One deadline: the earliest of the next tick and the relay timers. Relay retries (1, 2, 4, 5 s; 10-netcore.md, rule 14), `KEEPALIVE`s and `REGISTER`s keep their own times, so a new registration registers at once. A `PEER_PING` sent between ticks (rules 18, 19) replaces the path's last `PEER_PING`. A tick does not count a `PEER_PING` younger than `TICK / 2`, and sends no new one on that path: the next tick counts it.

## Health

14. `healthy` = some path of the peer is alive or new. A new peer is healthy until its first 2 pings are missed.
15. `Status{peer, path, healthy, poke}` goes out when `healthy` or the selected path changes, and when the current path's RTT moves 1 ms or more. `poke: true` on a switch, and on the first `PEER_PONG` after all paths were dead.
16. `PathInfo.rtt` is the RTT of `current` (rule 9), while it is alive. So the RTT is known while some path is alive: a dead `current` is replaced by an alive path in the same step (rule 21). A stalled link has no alive path, so it shows no RTT.
17. When a relay path dies, its registration is suspect at once: a `REGISTER` (10-netcore.md, rules 11, 13). A registration that retries already is left alone: its `SendFailed`s already counted (10-netcore.md, rule 18). This replaces the D55 stall probes.

## Events

18. `NetworkChanged` or a wake: every path of every peer gets a `PEER_PING` now. Paths are not marked dead. The suspect rounds of 10-netcore.md, rule 13 stay: the relay drops `SEND` from a new address until `REG_OK`.
19. A `REG_OK` the client accepts pings and pokes every peer routed through that registration now (10-netcore.md, rule 5).
20. A `RECV` of QUIC changes no liveness, RTT or health. Only `PEER_PONG`s, ticks and `SendFailed` do. It may move the route (10-netcore.md, rule 7).

## Selector

`select(current, paths) -> index` is a pure function over the peer's path list. Relay and direct are entries in one list, with no special case. The list holds the relay path first, then each direct path in the order it appeared. A peer of a direct connection (10-netcore.md › Contract) has one direct entry.

Each tick runs, per peer: the miss count (rule 7), then rule 22's count, then `select`, then the new `PEER_PING`s.

21. `current` dead: return the alive path with the lowest RTT. None alive: keep `current`. Ties go to list order. A new `current` (no sample yet, not dead) counts as alive here: it is kept (owner, D63).
22. `current` alive: each tick, per other alive path, `better += 1` when its newest sample, fresh since the last tick, is below `rtt_cur − max(MARGIN_ABS, rtt_cur / MARGIN_DIV)`; `rtt_cur` is `current`'s RTT (rule 9). Otherwise, a round without a fresh sample included, `better = 0`. So one low outlier counts for one round only. Return the path with `better ≥ BETTER_ROUNDS` and the lowest RTT, else keep `current`.
23. Every switch resets every `better` to 0. There is no dwell timer.
24. Each side selects alone. Asymmetric choices are fine: QUIC is path-blind, and receive takes every path.
25. A switch never calls `Connection::path_changed`: it resets RTT to `initial_rtt` but keeps bytes in flight (`connection/paths.rs:142–155`). quinn-proto keeps one RTT estimator and controller across paths; a few spurious retransmits after a switch cost bytes, not the bound.

## Direct paths (M2.5)

Hole punching (D63). Peers swap candidate lists end to end as link session records, ping each other's candidates at once, and so open both NATs. The relay only carries encrypted bytes. The path layer never depends on QUIC: a candidate list counts only when it arrives in the peer's link session.

| Name | Value (proposed) | Meaning |
|---|---|---|
| `MAX_CANDIDATES` | 8 | Candidates in one `CANDIDATES` |
| `PUNCH_INTERVAL` | 100 ms | Gap between punch `PEER_PING`s to one candidate |
| `PUNCH_BUDGET` | 5 s | Length of one punch round |

```
CANDIDATES  inner record 0x04 of a session DATA (16-link-handshake.md › Wire)
            [0x04][seq 8][n 1][addr 18 × n]
```

The signed form `[0x32][dst node_id 32][seq 8][n 1][addr 18 × n][sig 64]` of branch `feat/hole-punch` was never sent (D63, amended by D64). D64 step 7 kept its address list body for this record and deleted `SignedCandidates`.

26. Candidates of a node, in this order: the observed address of each registration that has one (home first), then each LAN address. A LAN address is an address of an interface that is up, not loopback and not IPv6 link-local (`fe80::/10`, which needs a scope id), in the socket's family, with the socket's port. A socket bound to one IP has only that one. Duplicates drop; the first `MAX_CANDIDATES` stay. The owner loop lists the interfaces at start and on each network change (12-node.md, rule 19a). IPv6 dual stack and port mapping are later.
27. Wire: `seq` is a big-endian `u64`. `addr` is 16 bytes of IPv6 (IPv4 as v4-mapped), then a 2-byte big-endian port. A record with `n > MAX_CANDIDATES`, fewer bytes than its fields, or an address with port 0, an unspecified, multicast or IPv4 broadcast IP, is dropped whole. Bytes after the last `addr` are ignored. At most 154 bytes. On receipt, loopback and IPv4 link-local addresses and repeats leave the list before rule 29: no peer reaches a node there.
28. Exchange: `CANDIDATES` goes only as a session record to a connected peer (16-link-handshake.md, rule 38), on its current path. A node announces its candidates to a peer when the peer becomes connected, and on each accepted `REG_OK` to every connected peer routed through that registration. A network change, a wake, a new observed address and a dead relay path each end in such a `REG_OK` (10-netcore.md, rules 5, 6, 11, 13). A node accepts at most one changed list per peer per 5 s; a later one is refused, unacked and unread. A `CANDIDATES_ACK` record with the list's `seq` (16-link-handshake.md › Wire) answers every list that rule 32 accepts and every resend of the last accepted one; a refused list gets none. The sender resends an unacked list with the same `seq` every `TICK`, at most 6 times, so the resends outlast the 5 s limit and a lost first list does not leave the pair on the relay.
29. A `CANDIDATES` that passes rule 32 replaces the peer's candidate list. When the list changed, the node answers with its own `CANDIDATES`; an unchanged list gets no answer. So one exchange ends after at most 3 distinct lists (`seq` values), each acked; resends of a list do not count. A `CANDIDATES` from a peer that is not connected is dropped: a dialer's first announce can reach the acceptor before the acceptor's connection is up, so the acceptor's own announce starts the exchange.
30. Punch round: only for connected peers, never for a grace or dial hold (16-link-handshake.md, rule 38), and at most one round per peer per 30 s. For `PUNCH_BUDGET`, every `PUNCH_INTERVAL`, the node sends a `PEER_PING` raw to each candidate of the peer that has no direct path yet, each with a fresh `t`. A round starts, or restarts with its full budget, when the node announces (rule 28), accepts a changed list (rule 29), or a direct path of the peer dies (rule 35), as after a NAT mapping reset with no OS event. That recovers only when the peer's NAT maps the same `ip:port` again (port-preserving): a candidate names one port (Limitations 9), and a new port needs a new list, which follows the next `REG_OK`. A round due within 30 s of the last one starts when the 30 s have passed. A round's pings stop when the peer's QUIC connection is gone (16-link-handshake.md, rule 38). There is no periodic re-punch: a later round needs one of those events. Volume: at most `PUNCH_BUDGET` / `PUNCH_INTERVAL` × `MAX_CANDIDATES` = 400 pings per round, per connected peer.
31. A raw `PEER_PONG` from a candidate counts when its `t` lies between the first and the last punch `PEER_PING` `t` of the round to that candidate; one from a new address counts only with the exact `t` of 16-link-handshake.md, rule 37's `PING` back. A stopped round (the connection ended) forgets its `t`s. It creates the candidate's direct path entry with that RTT sample: alive, like any path with a sample (rule 10). Punch pings to it stop; the tick pings it from then on. A node answers a raw `PEER_PING` from a candidate or direct path address of a tracked peer (rule 3); no nonce is needed: `t` ties a `PEER_PONG` to its `PEER_PING` (D63). From D64 step 6 the punch ping is a `PING` record of a session `DATA` sent raw to the candidate, and its `PONG` makes the path (16-link-handshake.md, rule 37).
32. Authenticity. A node accepts a `CANDIDATES` from connected peer `P` only when both hold, else drops it whole and its candidate list stays:
    - it arrives in a `DATA` of a confirmed session with `P`, inside the replay window (16-link-handshake.md, rule 21): the session key authenticates it and binds it to `P` and to this node;
    - `seq` is above the highest `seq` it accepted from `P` (order across retransmits and paths; kept while `P` is a link peer).

    A list in a valid session record whose `seq` equals the highest accepted one is a resend: not accepted again, the candidate list unchanged, but acked (rule 28).
33. The sender sets `seq` to its wall clock in UNIX ms, or to its last `seq` + 1 when the clock is not ahead of it. There is no signature: the record lives only inside the session (16-link-handshake.md › Sessions).
34. So only `P`'s session puts an address on the candidate list, and only a candidate becomes a direct path (rule 31). A forged, replayed or out-of-order `CANDIDATES` never adds a path.
35. A dead direct path that is not `current` is removed. Its address stays a candidate until the next list.
36. Each side punches alone, as it selects alone (rule 24). A peer with only a direct connection, or a node with relay `none` and only direct peers, never punches.
37. `direct` off (specs/features/settings.md, `lattice.connectivity.direct`; owner; proposed). `LinkHandle::set_direct(Direct::Off)` applies at once; `LinkConfig::with_direct` binds with it off. While it is off:
    - a dial sends no direct `INIT`, only the relay probe, and a direct `RESP` never wins (16-link-handshake.md, rule 43);
    - no `INIT` goes out on a direct path, and a raw `INIT` is dropped (16-link-handshake.md, rule 40);
    - no `CANDIDATES` goes out, and a received one is dropped, unacked;
    - no punch round runs or waits;
    - a raw `PING` gets no `PONG`, and a raw `PONG` makes no path and counts for none.

    Turning it off removes every direct path at once, with our unanswered direct `INIT`s and the responder sessions answered on a direct path that have not confirmed yet: a later `DATA` for one gets no session and makes no path. A peer whose current path was direct moves to its relay path in the same step, on the same connection (rule 21), and its `Status` pokes. A peer with no relay path has no path left and stalls. Turning it back on announces our candidates at once to every connected peer with a relay path (rule 28). That announce starts a punch round, within rule 30's 30 s limit. The round pings the candidates the peer gave before off; a list it sent while off was dropped (TBD: keep a list received while off for the next round, so a peer whose list changed then is punched too?).

## Kept and removed

| Mechanism | Fate |
|---|---|
| D55 stall check (`STALL_SILENCE`, `STALL_IDLE`, `unanswered_since`, `Tick.sent`, ack-eliciting tracking) | removed: rule 14 |
| D55 stall probes (`STALL_PROBE`, `PROBE_LOSS`, the poke on a relay `PONG`) | removed: rule 17 |
| M2.4 `PathSelector` (`crates/net/transport/src/path.rs`, `tests/path_sim.rs`) | removed: rules 21–25. Its 2 s silence rule also fell back on every idle link |
| Planned M2.5 direct probe and punch probes | replaced by `PEER_PING`; the 1 s ping keeps the direct NAT binding. Punching sends `PEER_PING`s too (rule 30) |
| `PUNCH_REQ` `0x20`, `PUNCH_GO` `0x21` and the punch nonce | dropped (D63): candidates go end to end as `CANDIDATES` session records (rules 28, 32); `t` ties a punch `PEER_PONG` to its `PEER_PING`. The types stay unassigned and decode as unknown |
| Relay registration `KEEPALIVE` (25 s) | kept: only it extends the 90 s `ttl` without a relay change |
| QUIC keep-alive (`KEEP_ALIVE`, 5 s) | kept, unchanged: pings never reach quinn-proto |
| Suspect round on a network change | kept (rule 18) |
| `select`, `count_better`, `better`, `fresh`, the margins (M2.16) | back with M2.5: rules 21–25 |

## Costs

IPv4 sizes; IPv6 adds 20 bytes per packet. `PEER_PING`/`PEER_PONG` are 9 bytes; from D64 step 6 a `PING` or `PONG` session `DATA` is 38 bytes (29 + 9). Through the relay, `SEND` adds 41 bytes and `RECV` 33.

| Item | Per node, per peer, per second |
|---|---|
| Direct path | sends 74 B, receives 74 B; from D64 step 6: 132 B each |
| Relay path | sends 156 B, receives 140 B; from D64 step 6: 214 B, 198 B |
| Relay load | 4 packets in and 4 out per second per connected pair |
| Punch round | at most `MAX_CANDIDATES` × 10 = 80 `PEER_PING`s per second per peer, for `PUNCH_BUDGET` |

## Limitations

1. Failover: the switch comes 2–3 s after the failure (rule 11), then 2 RTTs of the new path until input gets through. The 1–3 s requirement bounds path selection; the failover TTR may reach 3 s + 2 RTTs (3.12 s at a 60 ms RTT).
2. A better path is used after 2 better rounds: 2–3 s after it appears.
3. A lossy path that answers every other ping stays alive.
4. A 1 s cadence keeps a cellular radio out of idle; iOS suspends background pings.
5. The relay sees `PEER_PING`/`PEER_PONG` in clear and could forge a `PEER_PONG`. Not authenticated: a forging relay can already drop everything. Gone with D64: pings are session records.
6. One quinn-proto RTT estimator and controller span all paths (rule 25).
7. The relay never sees a `CANDIDATES`: it is a session record (rule 32), so the LAN addresses of both peers stay between them.
8. The `seq` guard lives while the peer is a link peer. A replayed `DATA` fails the session's replay window, and an old session's keys are gone, so an old `CANDIDATES` is never accepted again.
9. Symmetric NAT: a candidate names one port, so the punch fails and the link stays on the relay. No birthday probing (D63).
10. A candidate from the session is not proof that the peer still listens there: an on-path attacker at a listed address could answer `PEER_PING`s, and QUIC packets would go there until 2 missed pings fail it over. It can drop everything anyway (limitation 5).

## Open questions

- TBD: ping cadence on cellular, when idle, and in the background?

## Test plan

Pure `LinkCore` event sequences (`lattice-link`, `core::link` modules `select`, `punch` and `tests_ping`). No test simulates a network. Scenario timelines: [11-recovery-scenarios.md](11-recovery-scenarios.md) (S9 is the direct failover). The two-`Node` harness runs the end-to-end direct path tests.

| Test | Asserts |
|---|---|
| `one_lost_ping_never_stalls` | one `PEER_PONG` missing: the path stays alive |
| `two_missed_pings_mark_the_path_dead_within_3_s` | death 2–3 s after the failure; its registration suspect in the same step |
| `a_send_error_storm_shorter_than_2_ticks_never_stalls` | `SendFailed{unreachable}` storm that loses one tick's `PEER_PING`: one miss, no stall |
| `a_network_change_pings_now_and_shows_no_false_stall` | `PEER_PING` on every path in the same step; `healthy` stays true |
| `reg_ok_pings_at_once` | an accepted `REG_OK` sends a `PEER_PING` to every peer through it |
| `a_peer_ping_gets_its_pong_on_the_same_path` | rules 3–4 |
| `a_ping_just_before_a_tick_is_not_yet_missed` | rule 13: one miss, then a network change 10 ms before a tick: no stall |
| `a_reroute_keeps_the_pending_miss` | a `RECV` through another relay keeps the pending `PEER_PING`: misses still count |
| `select_*` tests | rules 21–23: failover to the lowest RTT, ties to list order, a dead `current` kept when none is alive, a new `current` kept |
| `jitter_around_the_margin_never_switches`, `one_low_outlier_counts_once`, `two_better_rounds_switch` | rule 22 |
| `a_candidates_exchange_ends_after_3_lists`, `a_refused_list_gets_no_ack` | rules 28–29 |
| `a_punch_round_ends_at_its_budget` | rule 30 |
| `a_lost_candidates_is_resent_until_acked`, `a_dead_direct_path_starts_a_punch_round`, `a_punch_round_stops_with_the_connection` | rules 28, 30, 32 |
| `a_punch_pong_creates_a_direct_path`, `a_dead_direct_path_that_is_not_current_is_removed` | rules 31, 35 |
| `a_candidates_outside_the_session_never_enters_the_path_list`, `a_replayed_or_stale_candidates_is_dropped` | rules 32–34 |
| `a_dead_current_path_fails_over_in_the_same_step` | rule 21, invariant 2: no instant shows a dead current path; the next QUIC datagram goes to the relay |
| `a_grace_peer_never_punches` | rule 30: an announce, a list, a round and a punch tick for a grace peer send nothing |
| `received_candidates_drop_loopback_link_local_and_duplicates`, `the_candidate_index_follows_the_lists` | rules 27, 29; 16-link-handshake.md, rule 40 |
| `a_ping_back_pong_needs_its_exact_t`, `a_stopped_round_forgets_its_stamps` | rule 31 |
| `ping_back_stamps_stay_capped`, `many_answering_candidates_never_evict_the_relay_path` | 16-link-handshake.md, rule 37 |
| `a_forged_unknown_index_keeps_the_direct_path`, `a_forged_unknown_index_from_a_second_live_path_keeps_the_current_one`, `a_rekey_that_fails_on_the_direct_path_moves_to_the_relay`, `crossing_relay_inits_keep_a_live_direct_path` | 16-link-handshake.md, rule 23 |
| `a_handshake_from_a_new_port_becomes_the_current_path`, `a_replayed_init_never_moves_the_current_path` | rule 21; 16-link-handshake.md, rules 18, 37 |
| `direct_off_falls_back_to_the_relay_on_the_same_session`, `direct_off_sends_no_candidates_and_never_punches`, `direct_off_drops_a_raw_init`, `direct_off_dials_a_non_relay_contact_unreachable`, `direct_on_again_punches_at_once` | rule 37 |

### Invariants

Checks per [.rules/verification.md](../../.rules/verification.md).

1. While the current path of a peer is alive, `PathInfo.rtt` is the min of its last 3 samples. A stalled peer has no alive path and no RTT. While some path is alive and `current` is not new, `current` is alive. Check: proptest `latency_is_known_while_a_path_is_alive`; proptest `current_is_alive_while_some_path_is`.
2. A path dies within 3 s of its failure, and a dead current path is replaced by an alive one in the same step. Check: `two_missed_pings_mark_the_path_dead_within_3_s`, `a_dead_current_path_fails_over_in_the_same_step`.
3. No flapping: between failovers, no upgrade without `BETTER_ROUNDS` consecutive better rounds, each on a fresh sample. Check: proptest `no_upgrade_without_2_better_rounds` over random RTT and loss series.
4. `select` is pure. Check: proptest `select_is_pure`.
5. Each QUIC datagram goes on the route `NetCore` holds for its peer when it is pulled. Check: harness proptest `packets_follow_the_cores_latest_route`.
6. No switch calls `Connection::path_changed`: quinn-proto keeps its RTT estimate. Check: harness `a_switch_keeps_quinns_rtt`.
7. Only an address of a `CANDIDATES` that passed rule 32 enters the candidate list, and only a candidate becomes a direct path. An injected, forged, replayed or stale `CANDIDATES` never enters the path list, even when its addresses answer every ping. Check: `a_candidates_outside_the_session_never_enters_the_path_list`, `a_replayed_or_stale_candidates_is_dropped` (`lattice-link`); harness `an_injected_candidate_answering_pings_never_carries_quic`.
8. A punch round sends at most `MAX_CANDIDATES` × `PUNCH_BUDGET` / `PUNCH_INTERVAL` punch `PEER_PING`s and none after its budget. Check: `a_punch_round_ends_at_its_budget`.
9. `CANDIDATES` decode never panics; `decode(encode(c)) == c`; a list over `MAX_CANDIDATES` or with a bad address is refused (rule 27); it is read only from a session record (rule 32). Check (`lattice-relay-proto`, record codec from D64 step 7): proptests `every_candidates_message_roundtrips`, `candidates_decode_never_panics`; test `candidates_have_their_wire_form`; fuzz target `relay_decode`.
10. Losing the direct path falls back to the relay without dropping the session (ROADMAP M2 › Done when; S9). Check: harness `losing_the_direct_path_falls_back_to_relay_without_dropping_the_session`; punching to direct first: `two_relay_nodes_punch_to_a_direct_path`.
11. A connected pair punches again without a `REG_OK` when a direct path dies or its first lists were lost, at most one round per 30 s (rules 28, 30). Check: `a_lost_candidates_is_resent_until_acked`, `a_dead_direct_path_starts_a_punch_round`; harness `a_port_preserving_nat_reset_returns_to_direct`.
