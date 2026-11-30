# 11 — Recovery scenarios (L1)

Status: draft
Owns: the timestamped event sequences that prove fast recovery, and the TTR each one shows. Rules: [10-netcore.md](10-netcore.md). Requirements: [specs/02-connectivity.md](../specs/02-connectivity.md) › Fast recovery.

## Summary

Each scenario is one `NetCore` test (`lattice-quic`, module `netcore`). The events in the table go in at their times, and the actions and state must match. A test feeds each relay answer at the assumed RTT. No test simulates a network.
Bare rule numbers refer to 10-netcore.md; "Node rule" to 12-node.md; "Relay rule" and "Paths rule" refer to 01-transport.md.

## Assumptions

- RTTs: deck–relay 30 ms (cellular: 80 ms), worker–relay 30 ms, so deck–worker 60 ms (cellular: 110 ms). DNS answers in 20 ms.
- Times are milliseconds from t = 0, the moment the deck has a working network (TTR start).
- The deck and the worker share one home relay `R`. "Input" is a keystroke typed during the outage; TTR ends when its echo reaches the deck.
- Rows marked *(assumed)* are not `NetCore` output: they are quinn-proto's or the peer's behavior, and the test feeds them as events. Except in S11, they assume bytes in flight stay below the congestion window, so a poke's PING goes out at once (Node rule 13; 12-node.md › Busy peer).
- The worker runs the same `NetCore` rules. Its quinn is poked when its own stall heals (rule 7), so its retransmissions do not wait for a backed-off PTO.

## TTR summary

| Scenario | Requirement | Same connection | TTR | Target |
|---|---|---|---|---|
| S1 Wi-Fi → Wi-Fi | FR2, FR3 | yes | 0.18 s | p50 ≤ 1 s, p95 ≤ 2 s |
| S2 Wi-Fi → cellular | FR3 | yes | 0.38 s | p50 ≤ 1 s, p95 ≤ 2 s |
| S3 NAT rebinding, no OS event | FR4 | yes | 3.2 s | ≤ 5 s |
| S4 Outage 30 s | FR5, FR7, FR8 | yes | 0.18 s | ≤ 2 s |
| S5 Outage 5 min | FR5 | no, resumed by cursor | 0.3 s | ≤ 2 s |
| S6 Sleep 10 min | FR6 | no, resumed by cursor | 0.86 s | ≤ 2 s |
| S7 Send-error storm | FR1 | yes | 0.18 s after the OS event | connection survives |
| S8 Relay restart | — | yes | 5.2 s (busy worker) to 10.2 s (idle worker) | none |
| S9 Direct → relay | — | — | planned with M2.5 | — |
| S10 Upstream loss, interface up | FR5 | yes | 2.18 s here; 0.18–5.18 s by timing | ≤ `REGISTER_RETRY` + 0.2 s without an OS event |
| S11 Outage 30 s, worker busy at its congestion window | FR5 | yes | 0.18 s | ≤ 2 s |
| S12 Network change while connecting | FR5 | new connection | 0.3 s | ≤ 2 s |

## S1 Wi-Fi → Wi-Fi, OS event (FR2, FR3) — `s1_wifi_switch`

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}` | `R` suspect round |
| 30 | `Recv{R, COOKIE}` (new source address) | `Send{R, REGISTER}` with the new cookie | — |
| 60 | `Recv{R, REG_OK}` | `Status{worker, relay·R, healthy, poke}` | round ended; poke (Node rule 13) |
| 120 | `Recv{R, RECV}`: ACK of the PING *(assumed)* | — | deck quinn retransmits the input |
| 180 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 180 ms |

The outage stayed under `STALL_SILENCE`, so no side stalled. TTR 0.18 s.

## S2 Wi-Fi → cellular, OS event (FR3) — `s2_wifi_to_cellular`

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}` | `R` suspect round |
| 80 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 160 | `Recv{R, REG_OK}` | `Status{worker, relay·R, healthy, poke}` | poke |
| 270 | `Recv{R, RECV}`: ACK *(assumed)* | — | retransmit |
| 380 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 380 ms |

TTR 0.38 s. TBD: an IPv6-only cellular network (NAT64) and the IPv4 deck socket (dual stack is M2.5 work)?

## S3 NAT rebinding, no OS event, user typing (FR4) — `s3_nat_rebinding`

The deck's NAT maps a new port at t = 0. The relay drops the deck's `SEND`s from it (Relay rule 2).

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `Tick{sent: [worker]}` (a first ack-eliciting send feeds a tick, Node rule 11) | — | `unanswered_since` 0 |
| 3000 | `Tick` (deadline) | `Status{worker, healthy: false}`, `Send{R, KEEPALIVE}` | stalled |
| 3030 | `Recv{R, PONG}` (new observed address) | `Send{R, REGISTER}` | probes stop; rebind round |
| 3060 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 3090 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}` | poke |
| 3150 | `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up |
| 3210 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 3.2 s |

TTR 3.2 s ≤ 5 s. A worker-side rebinding heals the same way once the worker sends. TBD: an idle worker sends only every `KEEP_ALIVE`, so it detects its own rebinding within 8 s. Add relay hints (10-netcore.md › Later options)?

## S4 Outage of 30 s, connection survives (FR5, FR7, FR8) — `s4_short_outage`

Before t = 0: at −30000 a `NetworkChanged` opened a suspect round; every `REGISTER` failed with `SendFailed{unreachable}`. At −27000 the deck stalled and shows `stalled`; retries doubled from 1 s up to 5 s (rule 14). The worker stalled too; its probes got `PONG`s, so its own registration stayed. QUIC holds the input on its stream.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}` (the last one failed, so no coalescing) | — |
| 30 | `Recv{R, COOKIE}` | `Send{R, REGISTER}` | — |
| 60 | `Recv{R, REG_OK}` | `Status{worker, healthy: false, poke}` | poke |
| 90 | Worker: `Recv{R, RECV}` (the deck's PING) *(assumed)* | Worker: `Status{deck, healthy, poke}` | worker pokes its quinn |
| 120 | `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up; input retransmitted in order |
| 180 | `Recv{R, RECV}`: echo *(assumed)* | — | TTR 180 ms |

Same connection, no resubscribe.

## S5 Outage of 5 min, new connection (FR5) — `s5_long_outage`

At −180000 the QUIC idle timeout (`SURVIVE_OUTAGE`) ended the connection on both sides. `Link` went lost and dialed on its backoff; each dial failed.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` (NetCore and `Link`) | `Send{R, REGISTER}`; `Link`: backoff reset, dial | connecting |
| 20 | Dial resolved the worker contact (specs/02-connectivity.md, rule 19a step 1). It names `R`, the home relay: no race | — | waits for `REG_OK` |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | QUIC Initial via `SEND` *(assumed)* | — |
| 180 | Handshake done *(assumed)* | Resubscribe at the held versions (02-sync.md, rule 1) | up |
| 240 | Missing deltas *(assumed)* | — | screen updated |
| 300 | Echo of the first new input *(assumed)* | — | TTR 300 ms |

TTR 0.3 s. A worker on another relay adds the race and a registration there: about 4 relay RTTs more. Without an OS event the dial waits for the backoff, up to `RECONNECT_MAX` (specs/02-connectivity.md, FR5).

## S6 Sleep of 10 min, then wake (FR6) — `s6_sleep_wake`

The deck sleeps at −600000. Its monotonic clock stops; the wall clock does not. The worker's idle timer ended the connection 120 s into the sleep.

| t | Event | Actions | State |
|---|---|---|---|
| −1500 | `Tick` with `wall` +600 s (rule 9) | `Send{R, REGISTER}` → `SendFailed{unreachable}` | suspect round; `Link`: backoff reset (wake notification) |
| −500 | `Tick` (retry after `REGISTER_FAST`) | `Send{R, REGISTER}` → `SendFailed{unreachable}` | wait doubles to 2 s |
| 0 | `NetworkChanged` (Wi-Fi joined) | `Send{R, REGISTER}` (the last one failed, so no coalescing) | — |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | `Status{worker, poke}` | poke |
| 120 | Stateless reset from the worker *(assumed; Link rule 2)* | — | connection ended; `Link` lost, waits 500 ms |
| 620 | `Link` dial (home registration live) | QUIC Initial via `SEND` | connecting |
| 740 | Handshake done, resubscribe *(assumed)* | — | up |
| 860 | Echo *(assumed)* | — | TTR 860 ms |

TTR 0.86 s ≤ 2 s. A 30 s sleep keeps the connection: no reset comes, and S4 applies.

## S7 Send-error storm on an interface switch (FR1) — `s7_send_error_storm`

| t | Event | Actions | State |
|---|---|---|---|
| −40 | `SendFailed{R, unreachable}` | `Send{R, REGISTER}` | suspect round (rule 18) |
| −40 | `SendFailed{R, unreachable}` (that `REGISTER`) | — | last `REGISTER` failed |
| −40 to 0 | 30 × `SendFailed{R, unreachable}` | — | no new round; quinn saw only loss |
| 0 | `NetworkChanged` | `Send{R, REGISTER}` (last one failed) | — |
| 30–180 | As S1 | — | TTR 180 ms |

The connection never ends on a send error.

## S8 Relay restart (no requirement; shows rule 11) — `s8_relay_restart`

`R` restarts at t = 0 and forgets every token. The deck sends input at 0. The relay drops `SEND`s to a node it no longer knows (Relay rule 12).

| t | Event | Actions | State |
|---|---|---|---|
| 3000 | `Tick` | `Status{worker, healthy: false}`, `Send{R, KEEPALIVE}` | stalled |
| 4000 | `Tick` | `Send{R, KEEPALIVE}` | probe 2 |
| 5000 | `Tick` | `Send{R, REGISTER}` | suspect round (rule 11) |
| 5060 | `Recv{R, REG_OK}` (after the `COOKIE` at 5030) | `Status{worker, healthy: false, poke}` | registered |
| 10060 | Worker re-registered *(assumed; idle worker: its first unanswered keep-alive at up to 5000, stall at 8000, probes, round at 10000)* | — | — |
| 10090 | `Recv{R, RECV}`: the worker's PING *(assumed)* | `Status{worker, healthy, poke}` | up; deck retransmits after the ACK |
| 10210 | Echo *(assumed)* | — | TTR 10.2 s |

A busy worker stalls at 3000 like the deck, and TTR is about 5.2 s. Relay hints would shorten both (10-netcore.md › Later options).

## S9 Direct → relay — planned

Lands with M2.5 and the per-peer `PathSelector` (01-transport.md, Paths rule 4).

## S10 Upstream loss, interface up (FR5) — `s10_upstream_loss`

The access point stays up, but its uplink fails from −20000 to 0. No OS event, no send error. Retries double from `REGISTER_FAST` up to `REGISTER_RETRY` (rule 14). Without an OS event, recovery waits for the next retry: TTR ≤ `REGISTER_RETRY` + about 0.2 s.

| t | Event | Actions | State |
|---|---|---|---|
| −20000 | `Tick{sent: [worker]}` | — | `unanswered_since` −20000 |
| −17000 | `Tick` | `Status{worker, healthy: false}`, `Send{R, KEEPALIVE}` | stalled |
| −15000 | `Tick` (2 probes lost) | `Send{R, REGISTER}` | suspect round |
| −14000, −12000, −8000, −3000 | `Tick` | `Send{R, REGISTER}` each, lost | waits 1, 2, 4, 5 s |
| 2000 | `Tick` | `Send{R, REGISTER}` | — |
| 2060 | `Recv{R, REG_OK}` (after the `COOKIE` at 2030) | `Status{worker, healthy: false, poke}` | wait reset; poke |
| 2120 | `Recv{R, RECV}`: ACK *(assumed)* | `Status{worker, healthy, poke}` | up |
| 2180 | Echo *(assumed)* | — | TTR 2.18 s |

TTR here 2.18 s; by the timing of the last retry before t = 0, from 0.18 s to 5.18 s. An OS event brings it down to S4. An uplink loss longer than `SURVIVE_OUTAGE` ends the connection; the dial then waits for the backoff (S5).

## S11 Outage of 30 s with a busy worker (FR5) — `s11_busy_sender`

The worker streams output to the deck when the deck's network drops at −30000. The worker's bytes in flight reach its congestion window, so its own `ping()` waits (Node rule 13). The deck's packets free it: the blocked worker still answers with an ACK and a PING outside its window (the quinn-proto fork, D57: a deliberate deviation from RFC 9002, at most one such packet per due ACK), and the deck's ACK of that newer packet number makes the worker declare its lost packets lost (12-node.md › Busy peer).

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` | `Send{R, REGISTER}` | suspect round |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | `Status{worker, healthy: false, poke}` | deck pings |
| 90 | Worker gets the PING; sends an ACK and a PING outside its window *(assumed)* | Worker: `Status{deck, healthy, poke}` | worker data held by its window |
| 120 | Deck gets them *(assumed)* | — | deck retransmits the input, with an ACK of the worker's newest packet |
| 150 | Worker gets it *(assumed)* | — | worker's lost packets declared lost; window frees; retransmits and echoes |
| 180 | Screen update reaches the deck *(assumed)* | — | TTR 180 ms |

TTR 0.18 s: about 2.5 relay RTTs after the deck's poke; when the deck has no input to retransmit, its ACK of the PING comes within its `max_ack_delay` (25 ms) instead. Check: harness test `a_busy_sender_recovers_on_the_peers_ack` (12-node.md, invariant 5): 0.1 s at a relay RTT of 20 ms, 6.2 s without the fork (the worker's PTO). The `NetCore` rows: `s11_busy_sender`. Residual edges: when the deck is not stalled and has nothing to send, the worker waits for the deck's keep-alive or its own PTO. When the deck is busy too, its poke waits for its own window, and recovery starts on the first PTO probe (12-node.md › Busy peer).

## S12 Network change while connecting (FR5) — `s12_change_while_connecting`

The link is lost; the deck is dialing over Wi-Fi A when it moves to Wi-Fi B at t = 0.

| t | Event | Actions | State |
|---|---|---|---|
| 0 | `NetworkChanged` (NetCore and `Link`) | `Send{R, REGISTER}`; `Link`: abandon the dial, backoff reset, dial at once | connecting |
| 20 | Dial resolved the worker contact; it names `R`, the home relay | — | waits for `REG_OK` |
| 60 | `Recv{R, REG_OK}` (after the `COOKIE` at 30) | QUIC Initial via `SEND` *(assumed)* | — |
| 180 | Handshake done, resubscribe *(assumed)* | — | up |
| 300 | Echo *(assumed)* | — | TTR 300 ms |

Without the rule, the old dial would run out its `CONNECT_TIMEOUT` of 5 s first.
