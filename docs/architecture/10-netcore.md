# 10 — NetCore and fast recovery (L1)

Status: draft
Owns: NetCore (the sans-IO connection core of a node), its events, actions, timers and routes; the deck `Link` FSM. The `Node` and owner loop that run it: [12-node.md](12-node.md). User-visible requirements: [specs/02-connectivity.md](../specs/02-connectivity.md) › Fast recovery. Decision: D55.

## Summary

Every connection decision of a node lives in one sans-IO struct, `NetCore`. It lives inside the node's sans-IO `Node`, next to the quinn-proto endpoint (D56; [12-node.md](12-node.md)). `Node` feeds it four events and executes its two actions. Nothing takes a lock.
A network change or a wake makes every relay registration suspect, so the node re-registers at once. It never waits for `KEEPALIVE` or `SILENCE_LIMIT`.
quinn stays path-blind on virtual addresses (D3). One QUIC connection survives Wi-Fi switches, cellular handovers and outages up to `SURVIVE_OUTAGE`.
Every scenario is a test that feeds a timestamped event sequence. No test simulates a network.

## Placement

| Part | Crate | Kind |
|---|---|---|
| `NetCore` | `lattice-quic`, module `netcore` (grew from `socket/relays.rs`) | sans-IO module |
| `RelayClient` (one per registration) | `lattice-relay-proto` | sans-IO, existing |
| `Node` and owner loop ([12-node.md](12-node.md)) | `lattice-quic` | `Node`: sans-IO over `quinn-proto` 0.11.19. Owner loop: thin tokio shell (D56) |
| `Link` | `lattice-deck-core` (`reconnect.rs`) | sans-IO, extends `Backoff` |
| OS events (`NWPathMonitor`, wake) | `lattice-deck` | I/O |

`NetCore` needs `lattice-relay-proto`. `lattice-transport` shares its row, so it may not depend on it (.rules/architecture.md, rule 1). `lattice-quic` (row 2) reaches it. So `NetCore` is a sans-IO module there, as `latticed-proc` keeps its journal core. M2.5 adds a `PathSelector` per peer.

Ownership (D56): `Node` is `NetCore`'s only caller, through `&mut self`, one event at a time. No lock or atomic guards it. Others see data derived from it only through the per-connection status the owner loop publishes (12-node.md, rule 12).

The `netcore` module imports no `tokio`, `quinn`, `std::net::UdpSocket`, `Instant::now` or `SystemTime::now`. Check: test `netcore_has_no_io_imports` scans the module's source files for these paths.
TBD: move `NetCore` to a row-3 core crate (`lattice-netcore`, a `brickie design` change) if the module boundary proves weak?

## State

| Field | Content |
|---|---|
| registrations | Home plus each dialed peer's relay (01-transport.md, Connect sequence step 7). Each: address, `RelayClient`, users, open round (none, suspect, or rebind), retry wait, time of the last `REGISTER` and whether a `SendFailed` followed it, probes sent in the current stall |
| peers | Per peer: virtual address, route, `last_rx`, `unanswered_since`, `healthy`, last `Status` sent |
| `last_tick` | Monotonic and wall time of the previous event, and the deadline the core returned |
| key, RNG | Node key for `REGISTER`. Nonce RNG: a CSPRNG seeded from OS entropy in production, a fixed seed in tests (.rules/verification.md, rule 2) |

A route is the next hop of a peer: a relay registration (`via` address and token). M2.5 adds direct addresses. A route's `path` is `(kind, via)`.

A round is open while a registration waits for the `REG_OK` of a re-registration. `NetCore` owns every round and its one retry timer. While a round is open, `RelayClient` only builds each `REGISTER` and checks answers; its own retry and rebind timers do not run. So one timer replaces the nonce. A suspect round starts on a network change, a wake, a local send failure, or lost stall probes. A rebind round starts on a `PONG` with a new observed address (Relay rule 16).

## Events in

| Event | Fields | Source |
|---|---|---|
| `Recv` | `from` (UDP source), `bytes` | Every datagram the node reads |
| `Tick` | `sent`: the peers the node sent an ack-eliciting QUIC packet to since the previous `Tick` (12-node.md, rule 11) | The deadline `NetCore` returned, or a first ack-eliciting send |
| `NetworkChanged` | — | Host: OS path change or wake (deck: `NWPathMonitor`, wake notification) |
| `SendFailed` | `to`, `kind`: `unreachable` (`ENETUNREACH`, `EHOSTUNREACH`, `EADDRNOTAVAIL`, `ENETDOWN`) or `other` | Any UDP send of the node that returned an error other than `WouldBlock` |

Every event also carries `now`, monotonic time since the node started, and `wall`, the wall clock in UNIX ms. Each call returns its actions and the next deadline.

## Actions out

| Action | Fields | `Node` does |
|---|---|---|
| `Send` | `to`, `bytes` | One UDP send. An error becomes `SendFailed`; nothing else sees it |
| `Status` | `peer`, `path`, `healthy`, `poke` | Publishes `path` and `healthy` to the peer's connections (Contract below). `poke: true` pings each connection to `peer` (12-node.md, rule 13) |

Config calls are not events: `set_home`, `acquire`, `release`, `route` and `forget` (the last connection to a peer is gone) keep their meaning (`netcore/config.rs`). They change the deadline at a time `NetCore` does not know, so after one no `Tick` counts as late until the next event (rule 9); the wall clock check still holds. The relay RTT stays in `RelayStatus`; the link RTT the UI shows is quinn-proto's smoothed RTT, in the connection's status `watch` (12-node.md, rule 11).

## Rules

### Every event

1. `NetCore` is deterministic. The same events in the same order give the same actions.
2. Each call returns its actions and the next deadline. `Node` executes them in order before the next event.

### `Recv`

3. A datagram from a relay `NetCore` neither holds nor is registering at is dropped (01-transport.md, Paths rule 10).
4. A relay message goes to its registration's `RelayClient`; Relay rules 15, 16 and 22 hold. Only the answer to the last `REGISTER` counts. The client sends with its old token until the matching `REG_OK`. The relay drops those `SEND`s once it processed the new `REGISTER` (Relay rule 9), and quinn retransmits them.
5. A `REG_OK` that ends an open round sends `Status{poke: true}` to every peer routed through that registration.
6. The first `PONG` in a stall ends its probes (rule 11). `RelayClient` reports a `PONG` with an unchanged address as `ClientEvent::Pong`. With an unchanged observed address it also sends `Status{poke: true}` to every peer routed through that registration: the relay path works. A `PONG` with a new observed address opens a rebind round instead (Relay rule 16); its `REG_OK` pokes (rule 5).
7. A `RECV` from a tracked peer sets `last_rx = now` and clears `unanswered_since`. Only `route` tracks a peer: a dial through a relay, or `Node` once an inbound connection through it is up. A `RECV` from any other source is only a packet for the endpoint, so junk sources cost no state, stalls or probes. It routes the peer through that relay (Connect sequence step 6). A changed route sends `Status{poke: false}` with the new `path`. A stalled peer becomes healthy and gets `Status{healthy: true, poke: true}`.

### `Tick`

8. Due `REGISTER`s and `KEEPALIVE`s go out on the client's own timers outside a round (`netcore/round.rs`, `drive`).
9. Wake, checked on every event before its own rules, not only on a `Tick`: the `NetworkChanged` rules run when `wall` advanced at least `WAKE_JUMP` more than `now` since the previous event, or when a `Tick` came at least `WAKE_JUMP` after its deadline. The first catches system sleep: monotonic clocks stop in it on macOS and Linux. The second catches a suspended process (iOS suspension, App Nap, `SIGSTOP`).
10. Stall check, per peer. A peer in `sent` with no `unanswered_since` gets `unanswered_since = now`. `sent` holds only ack-eliciting sends, and the first one is fed at once (12-node.md, rule 11), so `now` is its send time. A healthy peer stalls when `now - unanswered_since >= STALL_SILENCE`, or `now - last_rx >= STALL_IDLE`. A stall sends `Status{healthy: false, poke: false}` and a `KEEPALIVE` probe on the route's registration at once.
11. While stalled, a probe goes out every `STALL_PROBE`. Probes stop at the first `PONG`, or after `PROBE_LOSS` probes without one. Then that registration alone opens a suspect round (rule 13). This covers a relay that lost its table, for example by a restart.
12. The next deadline is the earliest of: each `RelayClient` deadline, `unanswered_since + STALL_SILENCE`, `last_rx + STALL_IDLE`, the next probe, the next suspect retry. There is no fixed tick.

### `NetworkChanged`

13. Every registration that is not stopped opens a suspect round: a `REGISTER` goes out at once, and its retry wait restarts at `REGISTER_FAST`. Exception: a registration already in an open round, whose last `REGISTER` is younger than `REGISTER_FAST` and got no `SendFailed{unreachable}`, sends nothing. Without it, network changes faster than two relay RTTs would replace every `REGISTER` before its answer, and no `REG_OK` would ever count.
14. Retries: an open round's first retry waits `REGISTER_FAST` (1 s). Each unanswered retry doubles the wait, up to `REGISTER_RETRY` (5 s, Relay rule 13). Any answer that matches the nonce (`COOKIE` or `REG_OK`) resets it to `REGISTER_FAST`. A slow relay is thus never cut off, and no RTT sample is needed.
15. A registration stopped on a relay id error stays stopped (Relay rules 26–28). A network change never resumes it.
16. `last_rx`, `healthy` and routes do not change. The stall check (rule 10) alone decides `healthy`.

### `SendFailed`

17. A send error is packet loss. It never reaches quinn and never ends a connection (FR1).
18. `unreachable` to the address of a registration with no open round opens a suspect round for that registration alone (rule 13). So a lost interface starts recovery even without an OS event. More `unreachable` errors in the same round only mark its last `REGISTER` as failed (rule 13).
19. `other` (for example `ENOBUFS`) changes nothing, and never marks a `REGISTER` failed. The node counts it for logs.

### Timers

All values are proposed.

| Name | Value | Used by |
|---|---|---|
| `KEEP_ALIVE` | 5 s | QUIC keep-alive (`tls.rs`, `KEEP_ALIVE`). Spec value now (specs/02, FR7) |
| `SURVIVE_OUTAGE` | 120 s | QUIC idle timeout (`tls.rs`, `SURVIVE_OUTAGE`), raised from 30 s in M2.14(d). Both sides set it; QUIC uses the smaller |
| `STALL_SILENCE` | 3 s | Rule 10, with unanswered sends |
| `STALL_IDLE` | 10 s (2 × `KEEP_ALIVE`) | Rule 10, idle peer |
| `STALL_PROBE` | 1 s | Rule 11 |
| `PROBE_LOSS` | 2 | Rule 11 |
| `REGISTER_FAST` | 1 s; doubles per unanswered retry, up to `REGISTER_RETRY` | Rules 13, 14 |
| `WAKE_JUMP` | 5 s | Rule 9 |

## Contract (`lattice-transport`)

Callers' existing methods do not change; two are added (01-transport.md › Transport trait):

- `Transport::network_changed(&self)`: the host forwards an OS path change or a wake. It never blocks; changes coalesce (12-node.md, rule 19). It becomes `NetworkChanged`.
- `async fn status_changed(&mut self) -> Result<LinkStatus, TransportError>` on `Conn`: the connection's next `LinkStatus{path, healthy}`, where `path` is a `PathInfo` that carries the RTT; the first call on each handle returns the current value at once. Once the connection ended, it returns the connection's error on every call: that is `Link`'s "connection ended" input (01-transport.md, Transport trait rule 5). It is runtime-agnostic: `lattice-transport` gets no tokio dependency. `lattice-quic` backs it with a tokio `watch` (12-node.md, rule 12).
- Direct-only mode (relay `none`) runs in the same `Node` with no home registration. `healthy` stays true until M2.5 adds direct routes. Best effort. So a direct connection to a dead peer shows `up` until the idle timeout ends it, up to `SURVIVE_OUTAGE` (120 s). The deck's `Link` UI (ROADMAP M2.14(e)) must account for this.

## Link (deck)

`Link` extends `Backoff` in `lattice-deck-core` (`reconnect.rs`). It is the only reconnect supervisor. States and texts: [specs/02-connectivity.md](../specs/02-connectivity.md) › Link states.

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
3. Input in `connecting` or `lost` is dropped with `deck.offline` (specs/02-connectivity.md, rule 12). It is never queued for a later connection.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). Every test below is a pure event-sequence test: timestamped events in, actions and state out. Module: `lattice-quic` `netcore`, unless named. `Node`, socket and handle invariants: [12-node.md](12-node.md) › Invariants.

1. A send error is packet loss, never a quinn-proto error (rules 17–19). Check: `a_send_failure_is_a_loss_not_an_error`; end to end: 12-node.md, invariant 1.
2. `NetworkChanged` sends one `REGISTER` per registration that is neither stopped nor coalesced, in the same step (rule 13). Check: `network_change_reregisters_every_relay_at_once`, `a_network_change_inside_a_fresh_round_sends_nothing`.
3. A registration in an open round sends a `REGISTER` again after `REGISTER_FAST`, doubling per unanswered retry up to `REGISTER_RETRY`, and resets on a nonce-matched answer (rule 14). A relay RTT up to 3 s, and a stale RTT sample after a move to a congested network, still register. Check: proptests `suspect_implies_register_within_its_wait`, `slow_relays_still_register` (with a stale-sample case).
4. Network changes at any rate still let a `REG_OK` count (rule 13). Check: proptest `flapping_networks_still_register`.
5. A wall-clock jump on any event, or a tick late by `WAKE_JUMP` or more, acts as `NetworkChanged` (rule 9). Check: `wake_marks_every_registration_suspect`, `a_wake_seen_on_a_recv_counts`, `a_late_tick_is_a_wake`.
6. Only the answer to the last `REGISTER` counts, and the client keeps its old token until it (rule 4). Check: `a_reg_ok_from_an_earlier_register_is_ignored`, `the_client_keeps_its_token_until_the_matching_reg_ok`.
7. A peer stalls exactly by rule 10. Check: `silence_with_unanswered_sends_stalls_after_three_seconds`, `two_missed_keepalives_stall_an_idle_peer`, `a_recv_heals_a_stalled_peer`.
8. A stall probes the route; a new observed address re-registers; probes stop at the first `PONG` or after `PROBE_LOSS` (rules 6, 10, 11). Check: `a_stall_probe_finds_a_nat_rebinding`, `probes_stop_at_the_first_pong`, `two_unanswered_probes_reregister`.
9. `Status{poke: true}` comes exactly from rules 5, 6 and 7: a round's `REG_OK`, a stall-ending `PONG` with an unchanged observed address, or a healed stall. A `PONG` with a new address never pokes. Check: `a_poke_comes_only_from_a_round_end_a_pong_or_a_healed_stall`, `a_pong_with_a_new_address_does_not_poke`.
10. `unreachable` errors open at most one round per registration (rule 18). Check: `repeated_send_failures_open_one_round`.
11. A stopped registration stays stopped across network changes (rule 15). Check: `a_network_change_never_resumes_a_stopped_registration`.
12. Same events, same actions (rule 1). Check: proptest `the_same_events_give_the_same_actions`.
13. Each scenario of [11-recovery-scenarios.md](11-recovery-scenarios.md) holds with its listed times. Check: one test per scenario, named in its heading.
14. `Link`: a network change resets the backoff and, in lost, dials at once; in connecting, it abandons the dial and dials at once; a stall never redials. Check (`lattice-deck-core`): `network_change_resets_the_backoff_and_dials_at_once`, `a_network_change_while_connecting_redials_at_once`, `a_stall_never_redials_while_the_connection_lives`, `input_while_lost_is_refused_never_queued`.

## Scenarios

Twelve scenarios; eleven are timestamped event sequences with one test each (S9 waits for M2.5): [11-recovery-scenarios.md](11-recovery-scenarios.md).

## Later options

Not part of D55. Listed so later milestones do not miss them.

- Relay hints: the relay answers a `SEND` from an address that is not its token's binding, or a `KEEPALIVE` with an unknown token, with a short hint. The node then re-registers at once. Fixes the idle worker cases of S3 and S8.
- M2.5: a `PathSelector` per peer with probe-based fallback, re-punch after a network change, DNS re-resolve, dual stack, 0-RTT on a new connection.

Out of scope: multipath, a TCP fallback, iOS background sockets, failover between relays, updating saved contacts (specs/02-connectivity.md, rule 31).

## Open questions

- TBD: does a wildcard-bound UDP socket keep working across an interface change on iOS and macOS? If not, the owner loop binds a new UDP socket.
- TBD: how are TTR p50 and p95 measured on real networks: a device lab script, or field telemetry?
- TBD: worker-side `NetworkChanged` on Linux (netlink)? Until then, a worker relies on rules 6, 9, 10 and 18.
