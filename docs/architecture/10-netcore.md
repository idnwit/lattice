# 10 — NetCore and fast recovery (L1)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: NetCore (the sans-IO connection core of a node), its events, actions, timers and routes; the deck `Link` FSM. Peer ping, path liveness, health, the selector and direct paths (signed candidates, punching): [13-path-control.md](13-path-control.md) (D58, D63). The `Node` and owner loop that run it: [12-node.md](12-node.md). User-visible requirements: [specs/core/01-connectivity.md](../specs/core/01-connectivity.md) › Fast recovery. Decision: D55.

## Summary

Every connection decision of a node lives in one sans-IO struct, `NetCore`. It lives inside the node's sans-IO `Node`, next to the quinn-proto endpoint (D56; [12-node.md](12-node.md)). `Node` feeds it four events and executes its two actions. Nothing takes a lock.
A network change or a wake makes every relay registration suspect, so the node re-registers at once. It never waits for `KEEPALIVE` or `SILENCE_LIMIT`.
Every second it pings each peer on each path (D58; [13-path-control.md](13-path-control.md)). Liveness, health and the link RTT come only from those pings.
quinn stays path-blind on virtual addresses (D3). One QUIC connection survives Wi-Fi switches, cellular handovers and outages up to `SURVIVE_OUTAGE`.
Every scenario is a test that feeds a timestamped event sequence. No test simulates a network.

## Placement

| Part | Crate | Kind |
|---|---|---|
| `NetCore` | `lattice-link`, module `core::netcore` (grew from `socket/relays.rs`; moved out of `lattice-quic` in D64 step 1, [15-link.md](15-link.md)) | sans-IO module |
| `RelayClient` (one per registration) | `lattice-relay-proto` | sans-IO, existing |
| `Node` and owner loop ([12-node.md](12-node.md)) | `lattice-quic` | `Node`: sans-IO over `quinn-proto` 0.11.19. Owner loop: thin tokio shell (D56) |
| `Link` | `lattice-deck-core` (`reconnect.rs`) | sans-IO, extends `Backoff` |
| OS events (`NWPathMonitor`, wake) | `lattice-deck` (`os.rs`, macOS), through NSH's `network()` and `wake_count()` (historical; NSH superseded by D67). TBD: which source feeds network and wake events in the GPUI deck? | I/O |

`NetCore` needs `lattice-relay-proto`, which `lattice-transport` may not reach (.rules/architecture.md, rule 1). D64 gives it its own crate, `lattice-link`, between `lattice-relay-proto` and `lattice-quic`, with the link handshake, the peers, the path selector and the punch rounds (13-path-control.md › Selector, Direct paths). Step 1 moved it there; the rest lands in later steps.

Ownership (D56): `Node` is `NetCore`'s only caller, through `&mut self`, one event at a time. No lock or atomic guards it. Others see data derived from it only through the per-connection status the owner loop publishes (12-node.md, rule 12).

The `netcore` module imports no `tokio`, `quinn`, `std::net::UdpSocket`, `Instant::now` or `SystemTime::now`. Check: test `netcore_has_no_io_imports` scans the module's source files for these paths; `core_has_no_io_imports` scans the whole `core` module of `lattice-link`.
~~TBD: move `NetCore` to a row-3 core crate (`lattice-netcore`, a `brickie design` change) if the module boundary proves weak?~~ Resolved by D64: `lattice-link`.

## State

| Field | Content |
|---|---|
| registrations | Home plus each dialed peer's relay (01-transport.md, Connect sequence step 7). Each: address, `RelayClient` (with its one retry timer), users |
| peers | Per peer: its path list and `current` (each path: route, `rtts[3]`, `missed`, last `PEER_PING` `t`, `fresh`, `better`; 13-path-control.md), its candidates, the highest `CANDIDATES` `seq` accepted, its punch round, last `Status` sent |
| candidates `seq` | The last `seq` the node signed (13-path-control.md, rule 33) |
| LAN addresses | The node's own LAN candidates, from the owner loop (13-path-control.md, rule 26) |
| ping base | Random 64-bit base of `PEER_PING` `t`, drawn at start (13-path-control.md, rule 1) |
| `last_tick` | Monotonic and wall time of the previous event, and the next tick |
| key, RNG | Node key for `REGISTER`. Nonce RNG: a CSPRNG seeded from OS entropy in production, a fixed seed in tests (.rules/verification.md, rule 2) |

A route is the next hop of one path: a relay registration (`via` address and token), or a direct address. A route's `path` is `(kind, via)`. The peer's route is that of its path.

A suspect round runs while a registration re-registers until its `REG_OK`. Each `RelayClient` owns its registration's one retry timer (Relay rule 13). `NetCore` only calls `RelayClient::suspect`: on a network change, a wake, an `unreachable` send error, or a dead relay path (rules 11, 13, 18). The client itself goes suspect on a `PONG` with a new observed address (Relay rule 16).

## Events in

| Event | Fields | Source |
|---|---|---|
| `Recv` | `from` (UDP source), `bytes` | Every datagram the node reads |
| `Tick` | — | The deadline `NetCore` returned: the next 1 s tick or a `RelayClient` timer (13-path-control.md, rule 13) |
| `NetworkChanged` | — | Host: OS path change or wake (deck: `NWPathMonitor`, wake notification) |
| `SendFailed` | `to`, `kind`: `unreachable` (`ENETUNREACH`, `EHOSTUNREACH`, `EADDRNOTAVAIL`, `ENETDOWN`) or `other` | Any UDP send of the node that returned an error other than `WouldBlock` |

Every event also carries `now`, monotonic time since the node started, and `wall`, the wall clock in UNIX ms. Each call returns its actions and the next deadline.

## Actions out

| Action | Fields | `Node` does |
|---|---|---|
| `Send` | `to`, `bytes` | One UDP send. An error becomes `SendFailed`; nothing else sees it |
| `Status` | `peer`, `path`, `healthy`, `poke` | Publishes `path` and `healthy` to the peer's connections (Contract below). `poke: true` pings each connection to `peer` (12-node.md, rule 13) |

Config calls are not events: `set_home`, `acquire`, `release`, `route`, `route_direct`, `set_lan` (the LAN addresses) and `forget` (the last connection to a peer is gone) keep their meaning (`netcore/config.rs`). `route` returns the `CANDIDATES` announce of a new peer (13-path-control.md, rule 28). No relay RTT is sampled (specs/core/01-connectivity.md, rule 26: parked until M2.10). The link RTT the UI shows is `PathInfo.rtt` from pings (13-path-control.md, rule 16), in the connection's status `watch` (12-node.md, rule 12).

## Rules

### Every event

1. `NetCore` is deterministic. The same events in the same order give the same actions.
2. Each call returns its actions and the next deadline. `Node` executes them in order before the next event.

### `Recv`

3. A datagram from a relay `NetCore` neither holds nor is registering at is dropped (01-transport.md, Paths rule 10).
4. A relay message goes to its registration's `RelayClient`; Relay rules 15, 16 and 22 hold. Only a `REG_OK` for one of the last 2 `REGISTER`s counts (rule 13). The client sends with its old token until the matching `REG_OK`. The relay drops those `SEND`s once it processed the new `REGISTER` (Relay rule 9), and quinn retransmits them.
5. A `REG_OK` the client accepts ends the suspect round. It sends `Status{poke: true}`, a `PEER_PING` and a `CANDIDATES` to every peer routed through that registration, and starts a punch round to each (13-path-control.md, rules 19, 28, 30).
6. A relay `PONG` (`0x04`) with an unchanged observed address changes nothing in `NetCore` (`ClientEvent::Pong`). A relay `PONG` with a new observed address makes the client suspect, unless it retries already (Relay rule 16). Its `REG_OK` pokes (rule 5).
7. A `RECV` from a tracked peer routes the peer through that relay (Connect sequence step 6). D64: only a relay a link handshake ran through is a path of the peer; a `RECV` from another relay is not taken (16-link-handshake.md, rules 37, 39). Only `route` tracks a peer: a dial through a relay, or `Node` once an inbound connection through it is up. A `RECV` from any other source is only a packet for the endpoint, so junk sources cost no state. A changed route sends `Status{poke: false}` with the new `path`. A QUIC `RECV` never changes path state or health (13-path-control.md, rule 20).
7a. A `PEER_PING` or `PEER_PONG` (first byte `0x30` or `0x31`, raw or inside `RECV`) goes to 13-path-control.md, rules 1–8 and 31. A `CANDIDATES` (`0x32`) inside a `RECV` goes to rules 28–34; a raw one is dropped.

### `Tick`

8. Due `REGISTER`s and `KEEPALIVE`s go out on the client's own timers (`netcore/relays.rs`, `Reg::drive`), at their own times (13-path-control.md, rule 13).
9. Wake, checked on every event before its own rules, not only on a `Tick`: the `NetworkChanged` rules run when `wall` advanced at least `WAKE_JUMP` more than `now` since the previous event. This catches system sleep: monotonic clocks stop in it on macOS and Linux. A suspended process (iOS suspension, App Nap, `SIGSTOP`) is no wake: its peer pings catch a dead path 2–3 s after it resumes (rule 10).
10. Ping tick, per peer: count a missed `PEER_PING` on each path, run the selector, then send the next ones (13-path-control.md, rules 7–15, 21–23, 35). `healthy` turns false when no path is alive or new: `Status{healthy: false, poke: false}`. It turns true on the next `PEER_PONG`, with a poke. A switch sends `Status{poke: true}` with the new path. This replaces the D55 stall check (D58).
11. A relay path that dies makes its registration suspect at once, unless it retries already (rules 13, 18; 13-path-control.md, rule 17). This covers a relay that lost its table, for example by a restart. It replaces the D55 stall probes.
12. The next deadline is the earliest of the next tick, every `TICK`, the next punch `PEER_PING` of a running round, and the `RelayClient` timers: retries, keepalives, silence (13-path-control.md, rules 13, 30; proposed).

### `NetworkChanged`

13. Every registration that is not stopped is suspect (`RelayClient::suspect`): a `REGISTER` goes out at once, and its retry wait restarts at `REGISTER_FAST`. Every path of every peer gets a `PEER_PING` at once (13-path-control.md, rule 18). A `REG_OK` matching either of the last 2 nonces is accepted, so one more network change inside a relay RTT never voids the answer. The older one installs its token but keeps the retries; only the newer one ends them. Accepted risk: OS events faster than about 10 per second each send a `REGISTER`, and hit the relay's per-source limit (Relay rule 20).
14. Retries: the client's first retry waits `REGISTER_FAST` (1 s). Each unanswered retry doubles the wait, up to `REGISTER_RETRY` (5 s, Relay rule 13). The `REG_OK` of the newest `REGISTER` ends the retries; the next suspect starts again at `REGISTER_FAST`. A slow relay is thus never cut off, and no RTT sample is needed.
15. Removed with D65: a registration never stops on a relay id error. Registrations retry (Relay rule 13).
16. Paths are not marked dead, and `healthy` and routes do not change. Only missed pings (rule 10) decide `healthy`.

### `SendFailed`

17. A send error is packet loss. It never reaches quinn and never ends a connection (FR1).
18. `unreachable` changes no path: a lost `PEER_PING` counts as missed at the next tick (13-path-control.md, rule 12). `unreachable` to the address of a registration that is not retrying makes it alone suspect (rule 13). So a lost interface starts recovery even without an OS event. More `unreachable` errors while it retries change nothing.
19. `other` (for example `ENOBUFS`) changes nothing. The node counts it for logs.

### Timers

All values are proposed.

| Name | Value | Used by |
|---|---|---|
| `KEEP_ALIVE` | 5 s | QUIC keep-alive (`tls.rs`, `KEEP_ALIVE`). Unchanged by D58: peer pings never reach quinn-proto |
| `SURVIVE_OUTAGE` | 120 s | QUIC idle timeout (`tls.rs`, `SURVIVE_OUTAGE`), raised from 30 s in M2.14(d). Both sides set it; QUIC uses the smaller |
| `TICK`, `MISSED_DEAD` | 13-path-control.md › Tick and liveness | Rules 10–12 |
| `REGISTER_FAST` | 1 s; doubles per unanswered retry, up to `REGISTER_RETRY` (`lattice-relay-proto`) | Rules 13, 14 |
| `WAKE_JUMP` | 5 s | Rule 9 |
| `PUNCH_INTERVAL`, `PUNCH_BUDGET`, `MAX_CANDIDATES` | 13-path-control.md › Direct paths | Rules 5, 7a, 10, 12 |

## Contract (`lattice-transport`)

Callers' existing methods do not change; two are added (01-transport.md › Transport trait):

- `Transport::network_changed(&self)`: the host forwards an OS path change or a wake. It never blocks; changes coalesce (12-node.md, rule 19). It becomes `NetworkChanged`.
- `async fn status_changed(&mut self) -> Result<LinkStatus, TransportError>` on `Conn`: the connection's next `LinkStatus{path, healthy}`, where `path` is a `PathInfo` that carries the RTT; the first call on each handle returns the current value at once. Once the connection ended, it returns the connection's error on every call: that is `Link`'s "connection ended" input (01-transport.md, Transport trait rule 5). It is runtime-agnostic: `lattice-transport` gets no tokio dependency. `lattice-quic` backs it with a tokio `watch` (12-node.md, rule 12).
- `PathInfo.rtt` is the RTT of the peer's path from pings: the minimum of its last 3 samples (13-path-control.md, rule 16). quinn-proto's RTT is not shown.
- Direct-only mode (relay `none`) runs in the same `Node` with no home registration. A direct connection is a path like any other: one direct entry, pinged raw every tick (`route_direct`). So `healthy` and `PathInfo.rtt` come from pings there too, and a dead peer shows `stalled` 2–3 s after it fails. A peer already tracked through a relay keeps its path list: a direct connection's address carries only that connection's packets, so it never joins the list of the relay connection.
- `PathInfo.kind` is the kind of the current path: `relay`, or `direct` once `select` switched to a direct path (13-path-control.md, rule 15).

## Link (deck)

`Link` extends `Backoff` in `lattice-deck-core` (`reconnect.rs`). It is the only reconnect supervisor. States and texts: [specs/core/01-connectivity.md](../specs/core/01-connectivity.md) › Link states.

| From | Input | To | Output |
|---|---|---|---|
| connecting | link opened | up | Backoff reset |
| connecting | dial failed | lost | Wait `Backoff::next_delay` |
| connecting | network changed | connecting | Abandon the dial, backoff reset, dial at once |
| up | `healthy: false` | stalled | — |
| stalled | `healthy: true` | up | — |
| up, stalled | new `status_changed` value | same | Refresh the shown path and RTT |
| up, stalled | connection ended | lost | Wait `Backoff::next_delay` |
| lost | wait over | connecting | Dial |
| up, stalled, lost | network changed | same | Backoff reset. In lost: dial at once |

1. A stall never redials: QUIC keeps the connection, and its streams keep the input in order (FR8).
2. After a sleep longer than `SURVIVE_OUTAGE`, the worker has closed the connection. The running worker answers the deck's next packets with a stateless reset, whatever its key. So the connection ends, and `Link` dials. The stable key (12-node.md, rule 14) matters only when the worker restarted meanwhile.
3. Input in `connecting` or `lost` is dropped with `deck.offline` (specs/core/01-connectivity.md, rule 12). It is never queued for a later connection.
4. `Link` is sans-IO. `Link::start` gives `Dial`. `Link::on` takes a `LinkEvent` and may return a `LinkAction`: `Dial` (drop any dial in progress, dial now) or `Wait(d)` (then feed `WaitOver`). Events: `Opened(path)`, `DialFailed`, `Status(LinkStatus)`, `Ended`, `WaitOver`, `NetworkChanged`. An event that does not fit the state changes nothing: a late status, a late dial result.
5. The owner polls `status_changed` only in up and stalled (`Link::polls_status`). `Err` is `Ended`; the owner then drops that handle and polls no more.
6. A dial counts as opened once the deck resubscribed (specs/core/01-connectivity.md, rule 11). The dial and the resubscribe share one `CONNECT_TIMEOUT`, and the deck serves commands offline during both. A failure before the end is `dial failed`.
7. `Link::input` says what input does now: `Send` in up and stalled, `Offline` in connecting and lost. The input notice counts follow `Notices` (`lattice-deck-core` `notice.rs`; specs/core/01-connectivity.md › Input notice).

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Every test below is a pure event-sequence test: timestamped events in, actions and state out. Module: `lattice-link` `core::netcore`, unless named. `Node`, socket and handle invariants: [12-node.md](12-node.md) › Invariants.

1. A send error is packet loss, never a quinn-proto error (rules 17–19). Check: `a_send_failure_is_a_loss_not_an_error`; end to end: 12-node.md, invariant 1.
2. `NetworkChanged` sends one `REGISTER` per registration that is not stopped, in the same step; a `REG_OK` for either of the last 2 `REGISTER`s counts (rule 13). Check: `network_change_reregisters_every_relay_at_once`, `a_reg_ok_for_one_of_the_last_2_registers_counts`.
3. A retrying registration sends its next `REGISTER` at most `REGISTER_RETRY` after the last one. Its waits are 1, 2, 4, 5, 5 s, restart on each suspect, and end on the `REG_OK` of the newest `REGISTER` (rule 14). A relay RTT up to 3 s still registers. Check: proptests `suspect_implies_register_within_its_wait`, `slow_relays_still_register`; `lattice-relay-proto`: `unanswered_registers_wait_1_2_4_5_5_s`, `suspect_registers_at_once_and_restarts_the_backoff`, `a_reg_ok_ends_the_retries`, `an_older_reg_ok_keeps_the_retries_until_the_newest`.
4. Network changes more than one relay RTT apart still let a `REG_OK` count; once the cookie is known, more than half a relay RTT apart (rule 13). Faster changes may void every answer until they slow down. Check: proptest `flapping_networks_still_register`.
5. A wall-clock jump of `WAKE_JUMP` or more on any event acts as `NetworkChanged`; a smaller jump or a late tick does not (rule 9). Check: `a_wall_clock_jump_on_any_event_is_a_wake`.
6. Only a `REG_OK` for one of the last 2 `REGISTER`s counts, and the client keeps its old token until one (rule 4). Check: `a_reg_ok_for_one_of_the_last_2_registers_counts`, `the_client_keeps_its_token_until_the_matching_reg_ok`; `lattice-relay-proto`: `a_reg_ok_matching_either_of_the_last_2_nonces_is_accepted`.
7. A peer is unhealthy exactly when its path is dead, and heals with a poke on the next `PEER_PONG` (rule 10). Check: `two_missed_pings_mark_the_path_dead_within_3_s`, `a_network_change_pings_now_and_shows_no_false_stall`, `a_pong_heals_a_stalled_peer`.
8. A dead relay path makes its registration suspect once; its `REG_OK` pings the peers through it (rules 5, 11). Check: `a_dead_relay_path_reregisters_at_once`, `reg_ok_pings_at_once`.
9. `Status{poke: true}` comes exactly from an accepted `REG_OK` (rule 5), the first `PEER_PONG` after every path was dead, or a switch (13-path-control.md, rule 15). A relay `PONG` never pokes. Check: `a_poke_comes_only_from_a_reg_ok_or_a_heal`, `a_relay_pong_never_pokes`, `two_better_rounds_switch`.
10. `unreachable` errors make a registration suspect at most once while it retries (rule 18). Check: `repeated_send_failures_send_one_register`.
11. A stopped registration stays stopped across network changes (rule 15). Check: `a_network_change_never_resumes_a_stopped_registration`.
12. Same events, same actions (rule 1). Check: proptest `the_same_events_give_the_same_actions`.
13. Each scenario of [11-recovery-scenarios.md](11-recovery-scenarios.md) holds with its listed times. Check: one test per scenario, named in its heading: a `NetCore` event sequence, or a two-`Node` harness test for S4, S8 and S11.
14. `Link`: a network change resets the backoff and, in lost, dials at once; in connecting, it abandons the dial and dials at once; a stall never redials. Check (`lattice-deck-core`): `network_change_resets_the_backoff_and_dials_at_once`, `a_network_change_while_connecting_redials_at_once`, `a_stall_never_redials_while_the_connection_lives`, `input_while_lost_is_refused_never_queued`, `every_transition_of_the_table_while_down`, `every_transition_of_the_table_while_linked`, `stalled_is_never_down`, `input_while_stalled_is_sent`, `a_lost_link_waits_the_backoff_then_dials`, `an_ended_connection_stops_status_polling`, `late_events_change_nothing`. Input notice counts: `notice` module tests in `lattice-deck-core`.
15. The path control invariants hold: 13-path-control.md › Invariants.

## Scenarios

Twelve scenarios, one test each: [11-recovery-scenarios.md](11-recovery-scenarios.md).

## Later options

Not part of D55. Listed so later milestones do not miss them.

- Relay hints: the relay answers a `SEND` from an address that is not its token's binding, or a `KEEPALIVE` with an unknown token, with a short hint. The node then re-registers at once. Pings already bound S3 and S8 to 2–3 s of detection, idle or busy (D58); hints would detect at the first `SEND`.
- After M2.5: DNS re-resolve, dual stack, port mapping, birthday probing for symmetric NAT, 0-RTT on a new connection. The selector and re-punch after a network change landed with M2.5 (D63).

Out of scope: multipath, a TCP fallback, iOS background sockets, failover between relays, updating saved contacts (specs/core/01-connectivity.md, rule 31).

## Open questions

- TBD: does a wildcard-bound UDP socket keep working across an interface change on iOS and macOS? If not, the owner loop binds a new UDP socket.
- TBD: how are TTR p50 and p95 measured on real networks: a device lab script, or field telemetry?
- TBD: worker-side `NetworkChanged` on Linux (netlink)? Until then, a worker relies on rules 6, 9, 10, 11 and 18.
