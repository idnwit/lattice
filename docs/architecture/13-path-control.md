# 13 — Path control: peer ping and path selector (L1)

Status: Accepted (D58). All numbers are proposed.
Owns: the peer ping, path liveness and RTT, peer health, and the path selector (parked until M2.5). Runs inside `NetCore` ([10-netcore.md](10-netcore.md)). Replaces the QUIC-traffic stall check and the stall probes of D55, the earlier 01-transport.md › Paths rules 4–6, and the M2.4 `PathSelector` (deleted in ROADMAP M2.16).

## Summary

Each node keeps one QUIC connection per peer. quinn-proto stays path-blind on the peer's virtual address (D3).
Every second, one node tick pings every path of every connected peer: direct, and end to end through the relay. The ping is outside QUIC.
So a node knows each path's liveness and RTT while any path is alive.
A pure function picks the send path: failover when the current path dies, upgrade after 2 better rounds. It lands with M2.5: until then a peer has one path.
Requirement (owner): a good path selected within 1–3 s of a change; latency known while some path is alive. A `stalled` link has no alive path, so it shows no RTT. This is a PoC design: compact code first.

## Options

QUIC migration (RFC 9000 §9) was rejected: PTO-driven, a cwnd and RTT reset, and a bigger fork.
Multipath QUIC (`noq`) or duplicating every packet was rejected for the PoC; `noq` stays the upgrade path (D3).
Chosen: one path at a time, picked by `NetCore` under QUIC from a 1 s peer ping.

## Wire

```
PEER_PING  [0x30][t 8]
PEER_PONG  [0x31][t 8]     t echoes the PEER_PING
```

The `PEER_` prefix keeps them apart from the relay `PONG` (`0x04`).

1. `t` = the node's random 64-bit base, drawn at start, plus `now` in µs, big-endian, wrapping. RTT = `now − (t − base)`.
2. Direct path: the bytes go raw in one UDP datagram. Relay path: they are the payload of `SEND`, and arrive as the payload of `RECV`.
3. A node answers a `PEER_PING` with a `PEER_PONG` on the same path: to the datagram's source, or by `SEND` to the `RECV`'s `src`. It answers only from addresses it would take QUIC from (01-transport.md, Paths rule 10), plus M2.5 punch candidates.
4. `PEER_PONG` is as long as `PEER_PING`, so it cannot amplify (Relay rule 23).
5. A `PEER_PONG` counts only when its `t` equals the last `PEER_PING` `t` on that path. There is no nonce table. So a path with an RTT of 1 s or more never answers in time.
6. Demux: first byte `0x30` or `0x31` goes to `NetCore`, raw or inside a `RECV` payload. The `lattice-relay-proto` codec reads `0x00–0x2F` as relay messages and `0x30–0x3F` as peer control (M2.16). The relay binary does not change: it forwards `SEND` payloads unread and drops a raw `0x30` (Relay rule 5). A direct connection is a direct path entry (10-netcore.md › Contract). Raw peer control from a source QUIC is not taken from is dropped.

## Tick and liveness

| Name | Value (proposed) | Meaning |
|---|---|---|
| `TICK` | 1 s | The one node timer. Pings every path; runs the relay timers |
| `MISSED_DEAD` | 2 | Missed pings that kill a path |
| `BETTER_ROUNDS` | 2 | Better rounds that switch (M2.5) |
| `MARGIN_ABS` | 10 ms | Upgrade margin (M2.5) |
| `MARGIN_DIV` | 5 | Upgrade margin: `rtt_cur / 5` (M2.5) |

State per path: `rtts[3]` (the last 3 samples), `missed: u8`, and the last `PEER_PING` `t`. The selector adds whether a sample came since the last tick and `better: u8` (M2.5).

7. Each tick, per path: if the last `PEER_PING` got no `PEER_PONG`, `missed += 1`. Then a new `PEER_PING` goes out. A young `PEER_PING` waits for the next tick (rule 13).
8. A `PEER_PONG` adds its RTT to `rtts` and sets `missed = 0`.
9. The path RTT is the minimum of its samples. There is no smoothing.
10. A path is **alive** when it has at least 1 sample and `missed < MISSED_DEAD`. It is **dead** when `missed ≥ MISSED_DEAD`. A path with no sample and `missed < MISSED_DEAD` is **new**.
11. Detection: a path dies 2–3 s after it fails, by the tick phase.
12. A send error is a lost packet (FR1): its `PEER_PING` counts as missed at the next tick, as on any path. A send-error storm shorter than 2 ticks never stalls.
13. One deadline: the earliest of the next tick and the relay timers. Relay retries (1, 2, 4, 5 s; 10-netcore.md, rule 14), `KEEPALIVE`s and `REGISTER`s keep their own times, so a new registration registers at once. A `PEER_PING` sent between ticks (rules 18, 19) replaces the path's last `PEER_PING`. A tick does not count a `PEER_PING` younger than `TICK / 2`, and sends no new one on that path: the next tick counts it.

## Health

14. `healthy` = some path of the peer is alive or new. A new peer is healthy until its first 2 pings are missed.
15. `Status{peer, path, healthy, poke}` goes out when `healthy` or the selected path changes, and when the current path's RTT moves 1 ms or more. `poke: true` on a switch (M2.5), and on the first `PEER_PONG` after all paths were dead.
16. `PathInfo.rtt` is the RTT of `current` (rule 9), while it is alive. So the RTT is known while some path is alive: from M2.5 a dead `current` is replaced by an alive path in the same step (rule 21). A stalled link has no alive path, so it shows no RTT.
17. When a relay path dies, its registration is suspect at once: a `REGISTER` (10-netcore.md, rules 11, 13). A registration that retries already is left alone: its `SendFailed`s already counted (10-netcore.md, rule 18). This replaces the D55 stall probes.

## Events

18. `NetworkChanged` or a wake: every path of every peer gets a `PEER_PING` now. Paths are not marked dead. The suspect rounds of 10-netcore.md, rule 13 stay: the relay drops `SEND` from a new address until `REG_OK`.
19. A `REG_OK` the client accepts pings and pokes every peer routed through that registration now (10-netcore.md, rule 5).
20. A `RECV` of QUIC changes no liveness, RTT or health. Only `PEER_PONG`s, ticks and `SendFailed` do. It may move the route (10-netcore.md, rule 7).

## Selector (lands with M2.5, parked)

Parked: while a peer has one path, no selector runs, and its code is gone. These rules stay as the spec M2.5 implements.

`select(current, paths) -> index` is a pure function over the peer's path list. Relay and direct are entries in one list, with no special case.

21. `current` dead: return the alive path with the lowest RTT. None alive: keep `current`. Ties go to list order.
22. `current` alive: each tick, per other alive path, `better += 1` when its newest sample, fresh since the last tick, is below `rtt_cur − max(MARGIN_ABS, rtt_cur / MARGIN_DIV)`; `rtt_cur` is `current`'s RTT (rule 9). Otherwise, a round without a fresh sample included, `better = 0`. So one low outlier counts for one round only. Return the path with `better ≥ BETTER_ROUNDS` and the lowest RTT, else keep `current`.
23. Every switch resets every `better` to 0. There is no dwell timer.
24. Each side selects alone. Asymmetric choices are fine: QUIC is path-blind, and receive takes every path.
25. A switch never calls `Connection::path_changed`: it resets RTT to `initial_rtt` but keeps bytes in flight (`connection/paths.rs:142–155`). quinn-proto keeps one RTT estimator and controller across paths; a few spurious retransmits after a switch cost bytes, not the bound.

Until M2.5 a peer has one path, its relay or its direct connection. M2.5 adds a direct entry next to the relay one, and `select`.

## Kept and removed

| Mechanism | Fate |
|---|---|
| D55 stall check (`STALL_SILENCE`, `STALL_IDLE`, `unanswered_since`, `Tick.sent`, ack-eliciting tracking) | removed: rule 14 |
| D55 stall probes (`STALL_PROBE`, `PROBE_LOSS`, the poke on a relay `PONG`) | removed: rule 17 |
| M2.4 `PathSelector` (`crates/net/transport/src/path.rs`, `tests/path_sim.rs`) | removed: rules 21–25. Its 2 s silence rule also fell back on every idle link |
| Planned M2.5 direct probe and punch probes | replaced by `PEER_PING`; the 1 s ping keeps the direct NAT binding |
| Relay registration `KEEPALIVE` (25 s) | kept: only it extends the 90 s `ttl` without a relay change |
| QUIC keep-alive (`KEEP_ALIVE`, 5 s) | kept, unchanged: pings never reach quinn-proto |
| Suspect round on a network change | kept (rule 18) |
| `select`, `count_better`, `better`, `fresh`, the margins (M2.16) | parked until M2.5: rules 21–25 stay |

## Costs

IPv4 sizes; IPv6 adds 20 bytes per packet. `PEER_PING`/`PEER_PONG` are 9 bytes. Through the relay, `SEND` adds 41 bytes and `RECV` 33.

| Item | Per node, per peer, per second |
|---|---|
| Direct path | sends 74 B, receives 74 B |
| Relay path | sends 156 B, receives 140 B |
| Relay load | 4 packets in and 4 out per second per connected pair |

## Limitations

1. Failover: the switch comes 2–3 s after the failure (rule 11), then 2 RTTs of the new path until input gets through. The 1–3 s requirement bounds path selection; the failover TTR may reach 3 s + 2 RTTs (3.12 s at a 60 ms RTT).
2. A better path is used after 2 better rounds: 2–3 s after it appears.
3. A lossy path that answers every other ping stays alive.
4. A 1 s cadence keeps a cellular radio out of idle; iOS suspends background pings.
5. The relay sees `PEER_PING`/`PEER_PONG` in clear and could forge a `PEER_PONG`. Not authenticated: a forging relay can already drop everything.
6. One quinn-proto RTT estimator and controller span all paths (rule 25).

## Open questions

- TBD: ping cadence on cellular, when idle, and in the background?
- TBD: fix the fork cases 2a and 2b, or move to ACK-only (decisions.md › D57)? Pings do not change them.
- TBD: a new `current` (no sample yet, not dead) is kept while another path is alive (rule 21), so no RTT shows until its first sample or its death. Should `select` treat a new `current` like a dead one? Matters from M2.5, with a second path.

## Test plan

Pure `NetCore` event sequences (`lattice-quic`, module `netcore`). No test simulates a network. Scenario timelines: [11-recovery-scenarios.md](11-recovery-scenarios.md) (S9 is the direct failover). M2.5 adds the selector tests: jitter around the margin, one low outlier, 2 better rounds, `select` over path lists, the margin, and proptests for no flapping and purity.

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

### Invariants

Checks per [.rules/verification.md](../../.rules/verification.md).

1. While the path of a peer is alive, `PathInfo.rtt` is the min of its last 3 samples. A stalled peer has no alive path and no RTT. Check: proptest `latency_is_known_while_a_path_is_alive`. M2.5: while some path is alive and `current` is not new, `current` is alive.
2. A path dies within 3 s of its failure. Check: `two_missed_pings_mark_the_path_dead_within_3_s`. M2.5: a dead current path is replaced by an alive one in the same step.
3. No flapping: between failovers, no upgrade without `BETTER_ROUNDS` consecutive better rounds, each on a fresh sample. Check (M2.5): a proptest over random RTT and loss series.
4. `select` is pure. Check (M2.5): a proptest.
5. Each QUIC datagram goes on the route `NetCore` holds for its peer when it is pulled. Check: harness proptest `packets_follow_the_cores_latest_route`.
6. No switch calls `Connection::path_changed`. Check (M2.5): a harness test.
