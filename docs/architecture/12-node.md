# 12 — Node and owner loop (L1)

Status: historical pre-greenfield design reference — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: the sans-IO `Node` (NetCore, quinn-proto endpoint and connections, tables), the tokio owner loop around it, the handle rules, the test harness. Decisions: D55, D56, D58, D61. NetCore rules: [10-netcore.md](10-netcore.md).

## Summary

Each node has one `Node`: a sans-IO struct that holds all network state. A thin tokio task, the owner loop, reads the one UDP socket, the handles' commands and the clock, feeds them to `Node`, and pulls datagrams from it while the socket is writable. Nothing takes a lock (D56).
Tests drive `Node` directly: no tokio, no socket.

quinn-proto `file:line` references cite upstream 0.11.19, which `lattice-quic` uses unpatched (D61).

D64 ([15-link.md](15-link.md)): `Node` holds a `LinkCore` instead of `NetCore`, the virtual addresses and the relay waits and probes, in the same owner task. Every connection's remote address is a link peer's `PeerAddr`. Rules 8–9 and invariant 11 go with the race; rules 2, 10, 11a, 15 and 23 and invariant 6 change as marked. `Node` passes `LinkHandle` calls to `LinkCore::command` unread. Implemented in D64 step 6. Where a rule below still names `NetCore`, `dial_at` or `add_peer`, read `LinkCore`, `LinkHandle::reach` plus `connect`. Rule 19's `QuicTransport::add_peer` is gone.

## Node

1. `Node::handle(now, wall, input) -> outputs`, `Node::poll_transmit(now) -> Option<Transmit>` and `Node::deadline()`. `Node` takes `&mut self` and has one caller: the owner loop, or a test.
2. `Node` holds `NetCore`, the `quinn_proto::Endpoint`, every `quinn_proto::Connection`, queued stream writes and each receive half's read credit (rule 17), routes (a plain map by virtual address), dial races and the connection reuse table (D4). It keeps no relay id pins: the host passes its pin to each dial (01-transport.md, Connect sequence step 3). It replaces the async `quinn` crate, `MagicSocket`, `socket/wait.rs` and the maps in `conn.rs` (D56).
3. Time: `now` is a `Duration` since the node started. `Node` keeps one `std::time::Instant` epoch, taken once at creation, and gives quinn-proto `epoch + now`. quinn-proto uses only differences of `Instant`s, so its behavior does not depend on the epoch's value. A test takes the epoch once and injects every `now`.

| Input to `handle` | Meaning |
|---|---|
| `Datagram{from, bytes}` | One UDP datagram read |
| `Command{id, cmd}` | A handle's request; `id` names its reply |
| `Signal(signal)` | A handle's close or drop signal (rules 18, 20): a connection's close latch, its last drop with the latch value, a send half's finish or drop, a receive half's drop (its read channel closed), the transport's drop. Or `ReadRoom`: a full read channel has room again (rule 17) |
| `Timer` | `deadline()` passed |
| `NetworkChanged` | The per-node change counter moved (rule 19) |
| `LocalAddrs(addrs)` | The node's LAN addresses with the socket's port (rule 19a) |
| `SendFailed{to, kind}` | A pulled `Transmit` failed to send, other than `WouldBlock` |

| Output of `handle` | Meaning |
|---|---|
| `Reply{id, value}` | Answer to a `Command` |
| `Read{conn, stream, item}` | The next chunk, end or error of a receive half, within its credit (rule 17) |
| `ReadFull{conn, stream}` | A receive half's credit ran out: the loop waits for room (rule 17) |
| `Publish{conn, status}` | New value for the connection's status (rule 12) |
| `Forget{conn}` | `Node` dropped the connection: every handle gone and quinn-proto drained it. The loop frees its channels |
| `Exit` | The loop ends (rule 22) |

Datagrams to send come only from `poll_transmit` (rule 5).

## Owner loop

4. The loop is one `select` over: a UDP receive, the command channel, the handles' close and drop signals and the read-room waits (rules 17–19), the change counter, and `sleep_until(Node::deadline())`. The deadline is the earliest of every connection's `poll_timeout` and the `NetCore` deadline. The loop reads `now` and `wall` once per input and makes no decision.
5. Pull: after each input, the loop calls `poll_transmit` and sends the datagram, while the socket is writable. On `WouldBlock` it keeps that one datagram, waits for writability, and pulls no more until it went out. Nothing is lost, and `Node` holds back everything else, except its own endpoint answers (version negotiation, stateless reset, refusal): it keeps at most 64 (proposed) and drops the oldest. On `Exit` the held datagram gets one more try.
6. Fairness: one iteration takes at most 32 ready datagrams, then at most 32 ready commands (proposed). It then pulls at most `LOOP_BUDGET` = 64 datagrams (proposed).
7. A failed send becomes `SendFailed`. Nothing goes back into quinn-proto: for it, the transmit is lost (FR1).

FR1: the owner loop turns every send error except `WouldBlock` into `SendFailed` (`owner.rs`, `send`), and `Node` feeds it to `NetCore` only. Before M2.14, quinn's driver ended the connection on it (quinn 0.11.12, `connection.rs:1061`, `:266`).

## One socket per node

8. One UDP socket carries everything: the home registration, every peer relay's registration, direct QUIC, and both legs of the dial race (relay probe and direct QUIC Initial; specs/core/01-connectivity.md, rule 19a). The per-dial transports of M2.13 are gone since M2.14(c). So `network_changed` and `status_changed` cover every link.
9. A `COOKIE` that answers a relay probe is admitted only from the probed `ip:port`, with the nonce of one of its probes (01-transport.md, Paths rule 10).

## Sends and routes

10. `poll_transmit` sends a quinn-proto transmit to a virtual address on the route `NetCore` holds for the peer: the path `select` returned last (13-path-control.md › Selector). It goes in `SEND` with the route's token, or raw to a direct address. No route, or no token yet: it drops it, and quinn-proto retransmits it.
11. Demux: a datagram, or a `RECV` payload, whose first byte is `0x30`–`0x37` is peer control (`PEER_PING`, `PEER_PONG`, `CANDIDATES`; from D64 step 6 the link's `INIT`, `RESP`, `DATA`, `COOKIE_REPLY`, `UNKNOWN_INDEX`, with pings and candidates inside `DATA`; 16-link-handshake.md › Wire) and goes to `NetCore`, never to quinn-proto (13-path-control.md, rule 6). Raw peer control is taken only from a known QUIC source or from a candidate or direct path address of a tracked peer (13-path-control.md, rule 31).
11a. Amended by D64: QUIC from any path of a peer with a link session reaches the endpoint as from its `PeerAddr`, and it may open a connection; endpoint answers go back through `LinkCore::send` (15-link.md, rules 16–17; 16-link-handshake.md › Admission). Until then: Direct path QUIC: a raw QUIC datagram from a direct path address of a peer reaches the endpoint as from the peer's virtual address. Checked first: the address of a direct connection keeps its own packets. If it would open a connection or needs an endpoint answer, it is dropped. quinn-proto's own decryption still guards each packet. `Node` tracks no QUIC sends for health: the D55 ack-eliciting tracking and its first-send `Tick` are deleted (D58).

## Status and poke

12. Status: `Node` publishes `LinkStatus{path, healthy}` per connection on each `NetCore` `Status` for its peer; `path` is a `PathInfo` whose RTT comes from pings (13-path-control.md, rules 15–16). Each connection keeps its last `healthy` and RTT, seeded from `NetCore`'s view of the peer when its handshake ends. A direct connection is a direct path entry, pinged like any other (10-netcore.md › Contract). `NetCore` sends a `Status` when the current path's RTT moves 1 ms or more, so `Node` no longer reads `Connection::rtt()`. When the connection ends (a close, a reset, the idle timeout), `Node` publishes the end once, with its error; every later value keeps it. Inside `lattice-quic` the loop writes status and end to one tokio `watch` per connection, and each `QuicConn` handle holds its own receiver. The contract exposes it runtime-agnostically (10-netcore.md › Contract; 01-transport.md, Transport trait rule 5).
13. Poke: on `Status{poke: true}`, `Node` calls `Connection::ping()` (quinn-proto 0.11.19, `connection/mod.rs:1302`) on each connection to the peer. The PING's ACK lets quinn-proto declare lost packets lost and retransmit them, before a backed-off PTO. A poke on the peer's return also warps to the PTO (Busy peer).
14. A path switch never calls `Connection::path_changed(now)` (`:1427`; 13-path-control.md, rule 25). It would reset RTT to `initial_rtt`, the congestion controller, the pacer and MTU discovery (`connection/paths.rs:142–155`), but keep bytes in flight, so a blocked sender would stay blocked. A switch pokes instead (rule 13).
15. (D64: after a restart of either side, the reset follows `UNKNOWN_INDEX` and a new handshake, within `TICK` plus 3 RTTs after the restarted node's `REG_OK`; 16-link-handshake.md, rule 52.) Stateless reset key: `quinn_proto::EndpointConfig::new` with an HMAC key derived from the node key (blake3 `derive_key`, context `lattice/1 quic stateless reset`, over the node's ed25519 signature of that context: deterministic, and only the key holder can make it). The HMAC is blake3 keyed. Implemented for the `Node` in M2.14(b); before, it was random per process. So a restarted node resets its peers' old connections at once.

### Busy peer

A busy sender's lost packets stay in flight, and a `ping()` waits while bytes in flight reach the congestion window (`connection/mod.rs:606–622`). quinn-proto 0.11.19 also holds back the sender's ACKs then: with stream data pending it skips the whole data space, the ACK frame included. So the peer has no newer packet number to acknowledge, and recovery waits for the sender's backed-off PTO (8.13 s after a 20 s outage in the harness).

Warp (D61): when a `Status{healthy: true, poke}` finds a connection unhealthy, the peer just came back (its first `PEER_PONG` after every path was dead). After the poke, `Node` fires the connection's next quinn-proto timer at once: it calls `handle_timeout` at the `poll_timeout()` instant, at most twice. After an outage that reaches the backed-off PTO; the keep-alive, often first, only queues a PING. The PTO probes pass the congestion window (RFC 9002, section 6.2.4). The peer's ACK of them runs the sender's loss detection (`:1555`), which declares the lost packets lost and frees the window.

A warp fires only timers before `last_rx + SURVIVE_OUTAGE`, where `last_rx` is when the connection's last QUIC datagram came. The idle timer is never earlier, so a warp never ends a connection.

So the busy worker resumes a few relay RTTs after its own first `PEER_PONG`, at its next tick (11-recovery-scenarios.md, S11): 1.1 s in the harness (relay RTT 20 ms). Both sides busy recover the same way, each on its own warp: 1.16 s, both sides together (`two_busy_senders_recover_together`).

TODO: quinn-proto does not say which timer is next, so another one (an ACK delay, the pacer) may fire instead, and the PTO then waits as before. A loss too short to kill a path warps nothing. After an outage of over 60 s a busy sender's PTO lies past its idle timer: nothing warps, the idle peer's connection times out, and the link redials (11-recovery-scenarios.md, S5; D61).


## Handles

`QuicTransport`, `QuicConn`, `QuicSend` and `QuicRecv` are the handles. They implement the `Transport`, `Conn` and stream traits themselves: no wrapper sits between them and the owner. Callers' existing `Transport` and `Conn` methods do not change; two are added (01-transport.md › Transport trait).

Modules of `lattice-quic`, each using only the ones below it: `api` (the handles and the dial rule) → `owner` (the loop; it builds the channel ends a handle is made of) → `node` (`Node`) → `msg` (commands, replies, signals). `NetCore` and the virtual addresses come from `lattice-link` (D64 step 1).

16. A handle sends a `Command` on a bounded `mpsc::Sender<Cmd>` and gets its reply on a oneshot. Reads are pushed instead (rule 17).
17. Read: the loop pushes reads. Each receive half has its own bounded channel of `READ_CHUNKS` = 8 chunks (proposed); a chunk holds at most 64 KiB (proposed).
    - `Node` keeps a credit per receive half: the free channel slots it knows of, `READ_CHUNKS` at first. It reads from quinn-proto only while the credit is above zero. So QUIC flow control holds the peer back, and nothing buffers past the channel.
    - `Node` reads only streams marked readable: by quinn-proto's `StreamEvent::Readable`, by a new stream (a peer's first frame raises no event), and by `ReadRoom`. A stream whose credit ran out with bytes left is so read again once room comes.
    - Each chunk, the end, or the stream's error is one `Read` output and spends one credit. The loop sends it with `try_send`, which always has room.
    - At zero credit `Node` outputs `ReadFull`. The loop then waits for a permit on that channel (`reserve`), next to its other signals. Once one is free, it feeds `Signal::ReadRoom` with the free slots it reads then. Only the loop sends on the channel, so that count never overstates the room.
    - The wait ends only when the reader took a chunk: the loop never spins on a full channel, and no stream waits while its channel has room.
    - `read(&mut self)` is a channel receive, so it is cancel-safe: `select!` cancels it on every command in `serve` (`lattice-deck/src/link.rs:292–301`). Bytes past the caller's buffer stay in the handle; the next `read` returns them first.
    - The end and an error are returned on that `read` and every later one. A closed channel (the loop exited) is `transport.closed`.
    - A dropped receive half closes its channel; the loop waits for that (`closed`), forgets the channel and feeds `RecvDropped`. `Node` stops the stream; bytes not taken are dropped with it.
    - A relay probe and a relay registration wait (`DialRelay`) are cancellable: the call carries a channel whose sender the caller's future holds. Its drop becomes `Signal::Cancelled`, and `Node` stops the work at once and answers (specs/core/01-connectivity.md, rule 19a step 4: the losing leg sends nothing more).
    - A reply whose caller is gone is dropped, with the channel ends in it. A drop sender dropped unsent counts as a drop (rule 20), so the handle's own drop signals follow. An opened or accepted stream is reset and stopped. A connection no other handle holds closes with the generic code, unless the reuse table points to it (rule 18; D4). So a cancelled `dial_at` closes its connection; a cancelled `connect` leaves it for reuse, as a dropped handle does.
    - `accept` and `accept_bi` are not cancel-safe: a cancelled call drops what it took, as above. The callers that cancel one are in `lattice-deck-core/src/pair.rs`: `read_request` cancels `accept_bi` at its pairing deadline and then refuses and closes that connection anyway; `serve_pairings` drops its pending `accept()` at teardown, so a connection arriving then is dropped like any unheld one (rule 18). `recv_datagram` is not cancel-safe; no caller cancels it today.
18. Close: `QuicConn` is `Clone` (`api/conn.rs`), so `close(&self)` writes the connection's `watch::Sender<Option<CloseReason>>` with `send_if_modified`, only while the value is `None`: the first close wins, and it never blocks. The connection's shared inner sends one oneshot on its last drop, carrying the current close value (`close_tx.borrow().clone()`). So a close always beats a later drop, whatever order the loop's `select` sees the two channels in (callers close then drop at once: `lattice-worker/src/host/conn.rs:56`, `lattice-deck-core/src/pair.rs:166,210`). A drop with no close leaves open only the connection the reuse table points to (D4); any other connection whose last handle dropped is closed with the generic code, as quinn's implicit close did (a `dial_at` connection, an inbound one the table did not take). A stream's `finish` sends its oneshot: the stream ends cleanly after the queued writes. A send half dropped without `finish` drops it unsent: `Node` drops the queued writes and resets the stream, so a peer never takes a cut stream for a whole one. Only `finish` ends a stream cleanly. A full command channel never loses them.
19. Other sync methods: `Transport::network_changed(&self)` increments a per-node `watch` counter; the loop sees each new value once, so changes coalesce. `HomeRelayHandle::set`, `add_peer_relay` and `QuicTransport::add_peer` become `async` and wait for their command's reply (chosen over a coalescing channel: it is simpler). `add_peer` is async since M2.14(b); `set` and `add_peer_relay` since M2.14(c). `relay_statuses` reads a `watch` of statuses the loop writes. Since D64 step 5 these are `LinkHandle::set_home` and `LinkHandle::relay_statuses`, and `add_peer_relay` is gone (15-link.md › Handle). `send_datagram` on a full command channel is a loss, like a lost UDP datagram.
19a. LAN addresses: the loop lists the interfaces (`if-addrs`, through `lattice_link::Lan`) at start and before each `NetworkChanged`, and hands them to `LinkCore::set_lan` (D64 step 7): every address of an interface that is up and not loopback, of the socket's family, with the socket's port; only the bound IP when the socket is bound to one (13-path-control.md, rule 26).
20. Live handles: each handle's close or drop signal is counted. `Node` knows the last handle is gone when every signal fired: every connection and stream dropped, and the transport's shared inner dropped.
21. The owner never calls or awaits a handle. It only sends on oneshots and writes `watch`es, which never block.
22. Exit: `shutdown()`, or the last handle gone (rule 20). `Node` closes every connection with the generic close code and runs until each peer was told, at most `SHUTDOWN_WAIT` = 1 s (01-transport.md, Transport rule 3). Then it outputs `Exit`.

TBD: what single-thread throughput must one owner reach (AEAD, header protection, copies), and at what link speed does one core per node become the limit?

## Harness and determinism

23. D64: the pipe and its `RelayEngine`s come from `lattice-link`'s `harness` feature, shared with the link's own harness (15-link.md › Harness). The harness drives two `Node`s directly, joined by a fake datagram pipe with an in-process `RelayEngine` (`lattice-relay-proto`). The test injects `now` and `wall` and pulls transmits as the loop does (rule 5). The pipe can drop, delay, rewrite source addresses, fail sends, and report `WouldBlock`. No tokio and no socket run.
24. Seeds. In tests, every random source is seeded:
    - quinn-proto's endpoint RNG: `EndpointConfig::rng_seed` (`config/mod.rs:158`);
    - connection IDs: the nonce seed of `KeyedCids` through `EndpointConfig::cid_generator` (`config/mod.rs:77`). quinn-proto's own generators call `rand::rng()` (`cid_generator.rs:80`, `:108`, `:138`);
    - TLS: a rustls `CryptoProvider` whose `secure_random` is a seeded RNG (not in M2.14(b): it needs a "test fake" lock exception, and ring's key exchange stays random anyway; see the TBD below);
    - the `LinkCore`'s draws: boot id, ephemerals, indexes and nonces (16-link-handshake.md, rule 7).

    In production each seed comes from OS entropy: `Node` passes none, and quinn-proto seeds its RNG from the OS.

    Connection IDs: `KeyedCids` (`node/seed.rs`), 16 bytes. A 12-byte nonce, `blake3::keyed_hash(nonce_seed, counter)`, then a 4-byte tag, `blake3::keyed_hash(cid_key, nonce)`. The nonce seed is fresh per run: the OS in production, `Seeds::cids` in tests. `cid_key` is 32 bytes, blake3 `derive_key` with context `lattice/1 quic connection id` over the node's signature of that context. So a restarted node validates its old IDs and resets them (rule 15), and IDs do not link across restarts. `validate` compares the tag in constant time. quinn-proto's `HashedConnectionIdGenerator` was rejected: its 64-bit FxHash key falls to a few observed IDs, and its 3-byte nonce lets an observer harvest reset tokens. Check: `old_cids_validate_across_a_restart`, `foreign_and_forged_cids_are_refused`, `cids_do_not_repeat`.

    The `Node` sends a fixed 1200-byte UDP payload on every path, PMTUD off (01-transport.md, Paths rule 7); direct-only mode lost PMTUD with M2.14(b).

TBD: byte-level determinism. Remaining sources: quinn-proto `rand::rng()` in `transport_parameters.rs:830` (a grease parameter), `token.rs:419`, `:487`, `:497` (address validation tokens) and `config/mod.rs:403`; rustls-ring key exchange ephemerals from ring `SystemRandom`; `ServerConfig::time_source`, which defaults to `SystemTime` (`token.rs:155`, `endpoint.rs:770`). A seeded `secure_random(&self)` and a fake `TimeSource` need "test fake" lock exceptions (.rules/architecture.md › Lock exceptions). Do harness tests compare behavior and timing only, or do we patch these?

Lost with the `quinn` crate: quinn-udp GSO, GRO and ECN. Acceptable at the fixed 1200-byte relay MTU (01-transport.md, Paths rule 7).

## Inbound caps

25. A link peer in grace, or a malicious relay, could open inbound connections without end. So `Node` caps the inbound connections in their handshake or waiting for `accept`:

    | Constant | Value (proposed) | Counts |
    |---|---|---|
    | `INBOUND_PER_PEER` | 4 | per `PeerAddr` |
    | `INBOUND_MAX` | 64 | all link peers |
    | `INBOUND_TRUSTED` | 16 of `INBOUND_MAX` | reserved for trusted NodeIds |
    | `HANDSHAKE_DEADLINE` | 10 s | from an inbound connection's first packet |

    Untrusted link peers share the other 48, so a throwaway-key flood never locks out a paired node (as 16-link-handshake.md, rules 14 and 32). An inbound connection still in its handshake at `HANDSHAKE_DEADLINE` is closed on the node's timer. Its peer's packets reset quinn's idle timer, so without the deadline it would hold a slot for good. An Initial past a cap gets `Endpoint::refuse`, sent back through the link. Dialed connections and accepted ones a host took do not count. The accept queue is bounded by `INBOUND_MAX`. Check: `an_inbound_flood_from_one_peer_is_capped`, `inbound_floods_from_many_peers_are_capped`, `a_trusted_peer_connects_past_an_untrusted_flood`, `a_handshake_that_never_finishes_is_closed_at_the_deadline`.

## Invariants

Checks per [.rules/verification.md](../../.rules/verification.md). All are harness tests (rule 23), `lattice-quic`.

1. A send error never ends a connection (rule 7). Check: `a_send_error_never_ends_the_connection`; proptest `a_send_error_never_yields_a_quinn_error`.
2. Health comes only from pings: a peer that answers pings stays healthy whatever QUIC sends, ACK-only or nothing (rule 11; 13-path-control.md, rule 20). Check: `an_ack_only_send_never_stalls` (one side only receives a bulk stream for 60 s).
3. Every datagram uses the route `NetCore` held for its peer when it was pulled (rule 10). Check: proptest `packets_follow_the_cores_latest_route`.
4. A poke makes each connection to the peer send an ack-eliciting packet in the next pulls (rule 13). Check: `a_poke_pings_every_connection`.
5. A busy sender recovers within 2 s of the peer's return, not on its backed-off PTO (Busy peer). Check: `a_busy_sender_recovers_on_the_peers_ack`, `a_busy_sender_recovers_after_a_40_s_outage`. A warp never fires the idle timer. Check: `a_warp_never_fires_the_idle_timer`. Two busy senders recover within 2 s, and within 200 ms of each other; PINGs never outnumber the ACKs sent and stop with the traffic (D61). Check: `two_busy_senders_recover_together`.
6. A restarted node resets its peers' old connections (rule 15). After D64: within `TICK` plus 3 RTTs after the restarted node's `REG_OK`, whichever side restarted (16-link-handshake.md, invariant 13). Check after D64: `a_restarted_acceptor_resets_the_old_connection`, `a_restarted_dialer_resets_the_old_connection`.
7. A cancelled `read` loses no bytes; the end and an error stay (rule 17). Check: `a_cancelled_read_keeps_its_bytes`, `a_read_returns_the_stream_error_then_keeps_it` (`api` module).
8. A reply whose caller is gone leaves nothing open: its stream is reset, and its connection, held by no other handle and not reused, closes; its handles are counted once (rule 17). Check: `a_dropped_reply_leaves_nothing_open`, `a_dropped_joined_dial_reply_counts_its_handle_once` (`owner` module).
9. Close, finish and drop arrive with the command channel full, and the first one wins (rule 18). Check: `close_survives_a_full_command_channel`, `a_clone_close_then_drop_closes_once`. Only `finish` ends a stream cleanly; a dropped send half resets it (rule 18). Check: `only_finish_ends_a_stream_cleanly`.
10. A held datagram goes out once writable, and nothing is lost (rule 5). Check: `a_held_transmit_goes_out_when_writable`.
11. Both race legs run on the one socket (rules 8, 9). Superseded by D64 step 6: no race; replaced by `an_unauthenticated_initial_opens_no_connection` and the link's dial flow tests. Check: `one_socket_carries_both_race_legs`, `a_cookie_from_an_unprobed_address_is_dropped`.
12. Network changes coalesce (rule 19). Check: `many_network_changes_reach_the_node_as_one`.
13. The last handle gone drains like `shutdown` (rules 20, 22). Check: `the_last_handle_drop_drains_like_shutdown`.
14. Same inputs and seeds, same outputs (rule 24). Check: proptest `the_same_inputs_give_the_same_outputs` (behavior and timing; bytes per the TBD above).
15. End to end on real quinn-proto: `a_relay_outage_recovers_on_the_same_connection` (the pipe drops the deck's datagrams for a while; scenario S4).
16. A connection's status follows its peer's health: `healthy` turns false when no path answers pings and true on the next `PEER_PONG`, on the same connection (rule 12; 10-netcore.md, rule 10). Check: `a_stall_publishes_unhealthy_then_healthy`.
17. A connection's end is published once, with its error, and every later value keeps it (rule 12). Check: `a_closed_connection_publishes_its_end`; through the handle, with the test as the owner: `status_changed_starts_with_the_current_value`, `status_changed_reports_the_end` (`api` module).
18. A silent peer's connection lives until `SURVIVE_OUTAGE`, then ends (10-netcore.md › Timers; specs/core/01-connectivity.md, FR5). Check: `a_silent_peer_ends_at_survive_outage`.
19. A slow reader holds the writer back: `Node` never pushes past the read channel, QUIC flow control stops the peer, and room in the channel wakes the loop (rule 17). Check: `a_slow_reader_holds_the_writer_back` (the harness fails any push past the channel); with the loop: `a_slow_reader_gets_every_byte`, `a_dropped_reader_leaves_no_channel_behind` (`owner` module).
20. One loop iteration takes at most 32 commands, even with no datagram waiting (rule 6). Check: `a_turn_takes_at_most_32_commands` (`owner` module).
21. Two relay nodes punch to a direct path, and an injected candidate never carries QUIC (rule 11a; 13-path-control.md, rule 32). Check: `two_relay_nodes_punch_to_a_direct_path`, `an_injected_candidate_answering_pings_never_carries_quic`. Losing the direct path falls back to the relay on the same connection: `losing_the_direct_path_falls_back_to_relay_without_dropping_the_session`. A switch never resets quinn-proto's RTT: `a_switch_keeps_quinns_rtt`.
22. The LAN list keeps interfaces that are up and not loopback, of the socket's family (rule 19a). Check: `lan_addresses_skip_loopback_and_the_other_family` (`owner` module).
