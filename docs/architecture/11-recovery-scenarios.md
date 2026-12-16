# 11 — Recovery scenarios (L1)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: the timestamped event sequences that prove fast recovery, and the TTR each one shows. Rules: [10-netcore.md](10-netcore.md). Requirements: [specs/core/01-connectivity.md](../specs/core/01-connectivity.md) › Fast recovery.

## Summary

Each scenario is one `NetCore` test (`lattice-link`, module `netcore`). The events in the table go in at their times, and the actions and state must match. A test feeds each relay answer at the assumed RTT. No test simulates a network. S4, S8 and S11 are two-`Node` harness tests instead (12-node.md, rule 23): they also show quinn-proto's and the relay's part.
Bare rule numbers refer to 10-netcore.md; "Node rule" to 12-node.md; "Path rule" to 13-path-control.md; "Relay rule" and "Paths rule" to 01-transport.md.

## Assumptions

- RTTs: deck–relay 30 ms (cellular: 80 ms), worker–relay 30 ms, so deck–worker 60 ms (cellular: 110 ms). DNS answers in 20 ms.
- Times are milliseconds from t = 0, the moment the deck has a working network (TTR start).
- The deck and the worker share one home relay `R`. "Input" is a keystroke typed during the outage; TTR ends when its echo reaches the deck.
- Rows marked *(assumed)* are not `NetCore` output: they are quinn-proto's or the peer's behavior, and the test feeds them as events. Except in S11, they assume bytes in flight stay below the congestion window, so a poke's PING goes out at once (Node rule 13; 12-node.md › Busy peer).
- The worker runs the same `NetCore` rules. Its quinn is poked when its own stall heals: its first `PEER_PONG` after all its paths were dead (Path rule 15).
- Ticks *(assumed phase)*: the deck ticks at t = 500 + k·1000, the worker at t = k·1000 (Path rules 7, 13). A tick pings each path, so a deck `PEER_PING` answered before t = 0 got its `PEER_PONG` at −440.
- `SEND·PEER_PING` is a `PEER_PING` inside `SEND`; `RECV·PEER_PONG` a `PEER_PONG` inside `RECV`. A bare `PONG` is the relay's (`0x04`).
- "Up again" is when the deck shows `up` after `stalled`: its first `PEER_PONG` after the path died.

## TTR summary

| Scenario | Requirement | Same connection | TTR | Up again | Target |
|---|---|---|---|---|---|
| S1 Wi-Fi → Wi-Fi | FR2, FR3 | yes | 0.18 s | never stalled | p50 ≤ 1 s, p95 ≤ 2 s |
| S2 Wi-Fi → cellular | FR3 | yes | 0.38 s | never stalled | p50 ≤ 1 s, p95 ≤ 2 s |
| S3 NAT rebinding, no OS event | FR4 | yes | 2.68 s; 2.2–3.2 s by tick phase | 2.62 s | ≤ 5 s |
| S4 Outage 30 s | FR5, FR7, FR8 | yes | 0.18 s | 0.12 s | ≤ 2 s |
| S5 Outage 5 min | FR5 | no, resumed by cursor | 0.3 s; 0.36 s from D64 | — | ≤ 2 s |
| S6 Sleep 10 min | FR6 | no, resumed by cursor | 0.86 s; 0.92 s from D64 | — | ≤ 2 s |
| S7 Send-error storm | FR1 | yes | 0.18 s after the OS event | never stalled | connection survives |
| S8 Relay restart | — | yes | 2.68 s, busy or idle worker | 2.62 s | none |
| S9 Direct → relay | FR9 | yes | 2.13 s; switch 2–3 s after the failure | never stalled | switch ≤ 3 s; TTR ≤ 3 s + 2 RTTs |
| S10 Upstream loss, interface up | FR5 | yes | 0.68 s; 0.18–1.18 s by tick phase | 0.56 s | ≤ `REGISTER_RETRY` + 0.2 s without an OS event |
| S11 Outage 30 s, worker busy at its congestion window | FR5 | yes | 1.15 s; 0.2–1.2 s by the worker's tick phase | 0.12 s | ≤ 2 s |
| S12 Network change while connecting | FR5 | new connection | 0.3 s; 0.36 s from D64 without a live session | — | ≤ 2 s |
| S13 Outage of 90 s across the rekey moment (D64) | FR5 | yes | 0.18 s | 0.12 s | ≤ 2 s |

## S1 Wi-Fi → Wi-Fi, OS event (FR2, FR3) — `s1_wifi_switch`

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` (Path rule 18; the relay drops it: new source) | `R` suspect round |
| 30 | `Recv{R, COOKIE}` (new source address) | `Send{R, REGISTER}` with the new cookie | — |
| 60 | `Recv{R, REG_OK}` | `Status{worker, relay·R, healthy, poke}`, `Send{R, SEND·PEER_PING}` (Path rule 19) | registered; poke (Node rule 13) |
| 120 | `Recv{R, RECV·PEER_PONG}`; `Recv{R, RECV}`: ACK of the poke *(assumed)* | — | path RTT sample; deck quinn retransmits the input |
| 180 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 180 ms |
| 500 | `Tick` | `Send{R, SEND·PEER_PING}` | last `PEER_PING` answered: no miss |

No path missed 2 pings, so no side stalled. TTR 0.18 s.

## S2 Wi-Fi → cellular, OS event (FR3) — `s2_wifi_to_cellular`

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` (dropped: new source) | `R` suspect round |
| 80 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 160 | `Recv{R, REG_OK}` | `Status{worker, relay·R, healthy, poke}`, `Send{R, SEND·PEER_PING}` | poke |
| 270 | `Recv{R, RECV·PEER_PONG}`; `Recv{R, RECV}`: ACK *(assumed)* | — | RTT sample; retransmit |
| 380 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 380 ms |

TTR 0.38 s. TBD: an IPv6-only cellular network (NAT64) and the IPv4 deck socket (dual stack is M2.5 work)?

## S3 NAT rebinding, no OS event, user typing (FR4) — `s3_nat_rebinding`

The deck's NAT maps a new port at t = 0. The relay drops the deck's `SEND`s from it (Relay rule 2). Relay messages for the old port no longer reach the deck *(assumed)*.

| t | Event | Actions | State |
|---|---|---|---|
| 500 | `Tick` | `Send{R, SEND·PEER_PING}` (dropped) | last `PEER_PING` (−500) answered |
| 1500 | `Tick` | `Send{R, SEND·PEER_PING}` (dropped) | `missed` 1 |
| 2500 | `Tick` | `Send{R, SEND·PEER_PING}` (dropped), `Status{worker, healthy: false}`, `Send{R, REGISTER}` | `missed` 2: relay path dead, stalled; suspect round (Path rule 17) |
| 2530 | `Recv{R, COOKIE}` (cookie for the new port) | `Send{R, REGISTER}` | — |
| 2560 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}`, `Send{R, SEND·PEER_PING}` | rebound; poke |
| 2620 | `Recv{R, RECV·PEER_PONG}`; `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up; input retransmitted |
| 2680 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 2.68 s |

TTR 2.68 s ≤ 5 s; by the tick phase, 2.2–3.2 s. The worker's pings to the old port are lost too, so its relay path dies and it re-registers; it heals at its first `PEER_PONG` after 2560. An idle worker detects its own rebinding the same way: pings need no traffic.

## S4 Outage of 30 s, connection survives (FR5, FR7, FR8) — harness `a_relay_outage_recovers_on_the_same_connection`

Before t = 0: at −30000 a `NetworkChanged` opened a suspect round; every `REGISTER` failed with `SendFailed{unreachable}`, and retries doubled from 1 s up to 5 s (rule 14). The harness test drops the deck's datagrams for 20 s instead, and checks the TTR below 1 s. The deck's last `PEER_PONG` came at −30440. The `PEER_PING`s of the network change at −30000 and of the tick at −29500 were lost (a send error is a lost packet, Path rule 12), so at −28500 its relay path missed 2 pings, and the deck shows `stalled`. The worker's relay path to the deck died too; it re-registered at its own relay. QUIC holds the input on its stream.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` (lost *(assumed)*) | — |
| 30 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 60 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}`, `Send{R, SEND·PEER_PING}` | poke |
| 90 | Worker gets the `PEER_PING` and the QUIC PING *(assumed)* | Worker: `PEER_PONG`, ACK | — |
| 120 | `Recv{R, RECV·PEER_PONG}`; `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up; input retransmitted in order |
| 180 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 180 ms |
| 1060 | Worker: its tick-1000 `PEER_PING` answered *(assumed)* | Worker: `Status{deck, healthy, poke}` | worker up |

Same connection, no resubscribe.

## S5 Outage of 5 min, new connection (FR5) — `s5_long_outage`

At −180000 the QUIC idle timeout (`SURVIVE_OUTAGE`) ended the connection on both sides. `Link` went lost and dialed on its backoff; each dial failed.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` (NetCore and `Link`) | `Send{R, REGISTER}`; `Link`: backoff reset, dial | connecting |
| 20 | Dial resolved the worker contact (specs/core/01-connectivity.md, rule 19a step 1). It names `R`, the home relay: no race | — | waits for `REG_OK` |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | QUIC Initial via `SEND` *(assumed)* | — |
| 180 | Handshake done *(assumed)* | Resubscribe at the held versions (02-sync.md, rule 1) | up |
| 240 | Missing deltas *(assumed)* | — | screen updated |
| 300 | Echo of the first new input *(assumed)* | — | TTR 300 ms |

TTR 0.3 s. Pings do not change it: a new connection recovers by its handshake. A worker on another relay adds the race and a registration there until D64 step 6: about 4 relay RTTs more.

D64 (16-link-handshake.md, rules 20, 25, 47): the peer was unheld once the connection ended, so the session's keys died 180 s after its last handshake, so the dial runs the link handshake after the `REG_OK`: `INIT` via `SEND` at 60, `RESP` at 120, then `CONFIRM` and the QUIC Initial at 120. Every later row moves by one deck–worker RTT: handshake done 240, missing deltas 300, echo 360. TTR 0.36 s ≤ 2 s. On another relay, the dial sends an anonymous probe and an `INIT` in one flight, and registers there only after a `COOKIE` with the pinned id (rules 43–44). Without an OS event the dial waits for the backoff, up to `RECONNECT_MAX` (specs/core/01-connectivity.md, FR5).

## S6 Sleep of 10 min, then wake (FR6) — `s6_sleep_wake`

The deck sleeps at −600000. Its monotonic clock stops; the wall clock does not. The worker's idle timer ended the connection 120 s into the sleep.

| t | Event | Actions | State |
|---|---|---|---|
| −1500 | `Tick` with `wall` +600 s (rule 9) | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` → `SendFailed{unreachable}` | suspect round; the wake's `PEER_PING` is younger than `TICK / 2`, so this tick does not count it (Path rule 13); `Link`: backoff reset (wake notification) |
| −500 | `Tick` (retry after `REGISTER_FAST`) | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` → `SendFailed{unreachable}` | `missed` 1; wait doubles to 2 s |
| 0 | `NetworkChanged` (Wi-Fi joined) | `Send{R, REGISTER}` | — |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | `Status{worker, healthy, poke}`, `Send{R, SEND·PEER_PING}` | poke; never stalled |
| 120 | Stateless reset from the worker *(assumed; Link rule 2)* | — | connection ended; `Link` lost, waits 500 ms |
| 620 | `Link` dial (home registration live) | QUIC Initial via `SEND` | connecting |
| 740 | Handshake done, resubscribe *(assumed)* | — | up |
| 860 | Echo *(assumed)* | — | TTR 860 ms |

TTR 0.86 s ≤ 2 s. Pings do not change it: the new connection recovers by its handshake. A 30 s sleep keeps the connection: no reset comes, and S4 applies.

D64: the wake ends every session older than `REJECT_AFTER` by the wall clock (16-link-handshake.md, rule 26). The accepted `REG_OK` makes the deck rekey its held peer (rule 24); the `INIT` goes once the registration holds a token (rule 47), and the completed handshake pokes (rule 27). Deck–worker RTT 60 ms:

| t | Event | Actions | State |
|---|---|---|---|
| 60 | `Recv{R, REG_OK}` | `INIT` via `SEND` | handshake |
| 120 | `RESP` | `CONFIRM`; `Status{poke}`: a QUIC PING via `SEND` | session |
| 180 | Stateless reset from the worker, through its link *(assumed)* | — | connection ended; `Link` lost, waits 500 ms |
| 680 | `Link` dial on the live session | QUIC Initial via `SEND` | connecting |
| 800 | Handshake done, resubscribe *(assumed)* | — | up |
| 920 | Echo *(assumed)* | — | TTR 920 ms ≤ 2 s |

An evicted session at the worker changes nothing: Noise_IK needs no state at the responder.

## S7 Send-error storm on an interface switch (FR1) — `s7_send_error_storm`

| t | Event | Actions | State |
|---|---|---|---|
| −40 | `SendFailed{R, unreachable}` | `Send{R, REGISTER}` | suspect round (rule 18); no path changes (Path rule 12) |
| −40 | `SendFailed{R, unreachable}` (that `REGISTER`) | — | retrying: no new `REGISTER` |
| −40 to 0 | 30 × `SendFailed{R, unreachable}` | — | no new `REGISTER`; quinn saw only loss |
| 0 | `NetworkChanged` | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` | — |
| 30–180 | As S1 | — | TTR 180 ms |

The connection never ends on a send error, and the storm, shorter than 2 ticks, never stalls it.

## S8 Relay restart (no requirement; shows Path rule 17) — harness `a_relay_restart_recovers_on_the_same_connection`

`R` restarts at t = 0 and forgets every token. The deck sends input at 0. The relay drops `SEND`s from and to a node it no longer knows (Relay rule 12).

| t | Event | Actions | State |
|---|---|---|---|
| 500, 1500 | `Tick` | `Send{R, SEND·PEER_PING}` each (dropped) | `missed` 0, then 1 |
| 2000 | Worker: relay path dead, `REGISTER` *(assumed; its pings at 0 and 1000 dropped)* | — | — |
| 2060 | Worker re-registered (after a `COOKIE`) *(assumed)* | — | — |
| 2500 | `Tick` | `Send{R, SEND·PEER_PING}` (dropped), `Status{worker, healthy: false}`, `Send{R, REGISTER}` | relay path dead, stalled; suspect round |
| 2530 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 2560 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}`, `Send{R, SEND·PEER_PING}` | registered; poke |
| 2620 | `Recv{R, RECV·PEER_PONG}`; `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up; input retransmitted |
| 2680 | Echo *(assumed)* | — | TTR 2.68 s |

Pings need no traffic, so an idle worker detects the restart as fast as a busy one. The worker heals at its tick-3000 `PEER_PING`.

## S9 Direct → relay, no OS event (FR9) — `s9_direct_to_relay`

The punched direct path is current (13-path-control.md › Direct paths). End to end: harness `losing_the_direct_path_falls_back_to_relay_without_dropping_the_session`. Direct RTT 20 ms *(assumed)*; ticks at t = 10 + k·1000 *(assumed phase)*. TTR here runs from the failure at t = 0.

| t | Event | Actions | State |
|---|---|---|---|
| −970 | `Recv{direct, PEER_PONG}` (the `PEER_PING` of −990) | — | direct alive, current; relay alive |
| 0 | direct path fails; input sent, lost | — | — |
| 10 | `Tick` | `PEER_PING` on both paths | direct: last `PEER_PING` answered; the relay path keeps answering |
| 1010 | `Tick` | `PEER_PING` on both paths | direct `missed` 1 |
| 2010 | `Tick` | `Status{worker, relay·R, healthy, poke}` | direct `missed` 2: dead; `select` fails over to relay |
| 2070 | `Recv{R, RECV}`: ACK of the poke *(assumed)* | — | input retransmitted |
| 2130 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 2.13 s |

The switch comes 2.01 s after the failure here; at most 3 s when the failure follows a `PEER_PONG` (Path rule 11). The TTR then adds 2 RTTs of the relay path: at most 3.12 s here, above the 1–3 s of FR9, which bounds the path selection. The relay path stayed alive, so the link never stalled. From D64 step 7 the dead direct path also starts a punch round (13-path-control.md, rule 30), so the pair returns to direct once the NAT maps again.

## S10 Upstream loss, interface up (FR5) — `s10_upstream_loss`

The access point stays up, but its uplink fails from −20000 to 0. No OS event, no send error. The deck's address does not change, and its registration lives (`ttl` 90 s): the client keeps its old token until a matching `REG_OK` (rule 4).

| t | Event | Actions | State |
|---|---|---|---|
| −17500 | `Tick` | `Send{R, SEND·PEER_PING}` (lost), `Status{worker, healthy: false}`, `Send{R, REGISTER}` (lost) | relay path dead (last `PEER_PONG` −20440); suspect round |
| −16500, −14500, −10500, −5500, −500 | `Tick` | `Send{R, REGISTER}` each, lost | waits 1, 2, 4, 5, 5 s, on the tick |
| 500 | `Tick` | `Send{R, SEND·PEER_PING}` | — |
| 560 | `Recv{R, RECV·PEER_PONG}` | `Status{worker, healthy, poke}` | up; poke |
| 620 | `Recv{R, RECV}`: ACK *(assumed)* | — | input retransmitted |
| 680 | Echo *(assumed)* | — | TTR 680 ms |
| 4500 | `Tick` | `Send{R, REGISTER}` | the client's next retry; its `REG_OK` ends the round and pokes again |

TTR here 0.68 s; by the tick phase, 0.18–1.18 s. An uplink loss longer than the `ttl` needs the round's next `REGISTER`: TTR ≤ `REGISTER_RETRY` + about 0.2 s. An OS event brings it down to S4. An uplink loss longer than `SURVIVE_OUTAGE` ends the connection; the dial then waits for the backoff (S5).

## S11 Outage of 30 s with a busy worker (FR5) — harness `a_busy_sender_recovers_on_the_peers_ack`

The worker streams output to the deck when the deck's network drops at −30000. The worker's bytes in flight reach its congestion window, so its own `ping()` and its ACKs wait (12-node.md › Busy peer). Peer pings are outside QUIC, so they pass the window. The worker is freed by its warp (D61): its first `PEER_PONG` after the outage fires its backed-off PTO at once. The PTO probes pass the window, and the deck's ACK of them makes the worker declare its lost packets lost.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}`, `Send{R, SEND·PEER_PING}` (lost *(assumed)*) | suspect round |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | `Status{worker, healthy: false, poke}`, `Send{R, SEND·PEER_PING}` | deck pings |
| 90 | Worker gets the `PEER_PING` and the QUIC PING; sends a `PEER_PONG` *(assumed)* | — | worker data and ACKs held by its window |
| 120 | `Recv{R, RECV·PEER_PONG}` | `Status{worker, healthy, poke}`; the deck warps | up; deck retransmits the input *(assumed)* |
| 150 | Worker gets the input *(assumed)* | — | echo held by its window |
| 1000 | Worker tick: `PEER_PING` *(assumed)* | — | — |
| 1060 | Worker gets the `PEER_PONG`: healthy, poke, warp *(assumed)* | — | PTO probes pass its window |
| 1090 | Deck gets the probes and ACKs them *(assumed)* | — | — |
| 1120 | Worker gets the ACK *(assumed)* | — | lost packets declared lost; window frees; retransmits and echoes |
| 1150 | Echo reaches the deck *(assumed)* | — | TTR 1150 ms |

TTR 1.15 s: the worker's next tick after the deck re-registered, then 2.5 deck–worker RTTs. By the worker's tick phase, 0.2–1.2 s. Check: harness test `a_busy_sender_recovers_on_the_peers_ack` (12-node.md, invariant 5): 1.1 s at a relay RTT of 20 ms; 8.13 s without the warp (the worker's backed-off PTO). When the deck is busy too, it recovers the same way on its own warp (`two_busy_senders_recover_together`: 1.16 s, both sides together). Residual edge: a loss too short to kill a path warps nothing, and a busy sender waits for its PTO (12-node.md › Busy peer).

## S12 Network change while connecting (FR5) — `s12_change_while_connecting`

The link is lost; the deck is dialing over Wi-Fi A when it moves to Wi-Fi B at t = 0.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` (NetCore and `Link`) | `Send{R, REGISTER}`; `Link`: abandon the dial, backoff reset, dial at once | connecting |
| 20 | Dial resolved the worker contact; it names `R`, the home relay | — | waits for `REG_OK` |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | QUIC Initial via `SEND` *(assumed)* | — |
| 180 | Handshake done, resubscribe *(assumed)* | — | up |
| 300 | Echo *(assumed)* | — | TTR 300 ms |

Without the rule, the old dial would run out its `CONNECT_TIMEOUT` of 5 s first. D64: a session younger than 180 s keeps these times. Otherwise the dial runs the link handshake after the `REG_OK`: `INIT` at 60, `RESP` and the Initial at 120, handshake done 240, echo 360. TTR 0.36 s (16-link-handshake.md, rules 20, 47).

## S13 Outage of 90 s across the rekey moment (FR5, D64) — `lattice-quic` `an_outage_across_the_rekey_keeps_the_session`

From D64 (16-link-handshake.md, rules 24–25). The deck's session with the worker was confirmed at −150000, so its rekey was due at −30000, inside the outage; that `INIT` was lost. The deck's last record from the worker came at −90440. The peer stays held: the QUIC connection lives to its idle timeout `SURVIVE_OUTAGE` of 120 s. So does the old session: a held peer's last session stays valid until a newer one confirms or 120 s pass with no record. Before t = 0 the deck behaves as in S4.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}`; rekey due (rule 24), waits for the token (rule 47) | — |
| 30 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 60 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}`; `SEND·DATA{PING}` on the old keys; `SEND·INIT` | poke; rekeying |
| 90 | Worker gets the `PING`, the QUIC PING and the `INIT` *(assumed)* | Worker: `PONG`, ACK, `RESP` | — |
| 120 | `RECV·DATA{PONG}`; `RECV` ACK *(assumed)*; `RECV·RESP` | `Status{worker, healthy, poke}`; `CONFIRM` | up; new session; input retransmitted in order |
| 180 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 180 ms |

Same connection, no resubscribe. TTR 0.18 s ≤ 2 s, as S4: the rekey runs beside the traffic and never blocks it. Past 120 s without a record, the connection ends by its idle timeout and S5 applies.
