# Roadmap

Status: draft
Owns: milestone order, milestone scope, and exit criteria. Behavior lives in [specs/](specs/); design lives in [architecture/](architecture/).

## Summary

Four milestones, each one a working product slice:

1. **M1** Platform frame, app instances, and the terminal app over a direct link.
2. **M2** Relay (per-node home relay), hole punching, real pairing, settings, iOS deck.
3. **M3** First coding agent: Claude Code.
4. **M4** WASM runtime for runners and viewers, with node metrics as the first example.

Each milestone ends with an end-to-end test of its exit criteria.
Work order inside a milestone follows [architecture/09-platform-l1.md](architecture/09-platform-l1.md): bottom-up, one PR per crate or per sans-IO core.

## M1 — Platform frame, app instances, terminal app, direct link

Goal: a macOS deck creates a `terminal` app instance on a worker over QUIC on plain UDP. Restarting `latticed` never kills the shell and restores the instance.
The instance model and create API ship here (D27). Runners and viewers, `terminal` included, are WASM packages already (D42, D44).

M1 is a temporary step away from D2 (relay first). The worker dials the deck `ip:port` from the invite, and the deck dials the worker `ip:port` it learned while pairing. M2 restores D2.

Status values: `done` (exit criteria met and tested), `partial` (code landed, a criterion is open), `todo`.

| # | Goal | Crates | Done when | Status |
|---|---|---|---|---|
| M1.1 | Proc IPC v1 codec: TLV, `Hello`, journals (`Open`, `Trim`, `Drop`), spawn, write, resize, subscribe, gap, exit | `lattice-proc-ipc` | Its 6 contract tests pass. Golden v1 fixtures and a fuzz target exist | done: golden v1, proptest properties, `fuzz/` target `proc_ipc_decode` (nightly) |
| M1.2 | Process daemon: PTYs, per-instance journals with budget and trim, fan-out, poll loop, unix socket | `latticed-proc` | A test client opens a journal, spawns `sh`, writes, and reads back. Journal tests pass across eviction and trim. Proptest covers the journal | done |
| M1.3 | Sync wire: postcard frames with `u32` length, `Hello`, `Subscribe`, `Change`, `Action` | `lattice-sync-proto` | Its 3 contract tests pass, including split reads | done |
| M1.4 | Local worker host: proc client, journal subscriptions, sessions, sync session to decks | `lattice-worker` | Its contract tests pass against a real `latticed-proc`, with no network | done |
| M1.4a | App SDK: synced types and `#[derive(Synced)]` (copied from `realtime-workspace`). Done: laws and postcard roundtrips pass under proptest | `lattice-state`, `lattice-state-macros` | Type laws hold under proptest: apply after commit, rollback, one encoding | done |
| M1.4b | Apps runner: `worker/apps`, `create`/`close`, params validation, state stream with a 1024-delta queue, `terminal` app | `lattice-worker`, `lattice-sync-proto` | `create{terminal}` opens a journal and a shell. `close` waits for exit, then drops it. Two instances never read each other's state. A shell `exit` closes the instance | done (WASM runner, D42) |
| M1.4c | Restore from journals: rebuild runners from `meta`, replay with effects dropped, `clear` trims, `Gap` marks `degraded` | `lattice-worker` | After a `latticed` restart every instance returns with the same `iid` and screen. Replay writes nothing to a PTY | done: restore and replay unit-tested; `an_instance_survives_a_latticed_restart` (`crates/lattice/tests/restart.rs`) |
| M1.5 | Direct-only transport: quinn on a plain UDP socket, TLS bound to the ed25519 node key, NodeId pinning | `lattice-quic`, `lattice-transport` | Two local processes echo on a bi stream. A wrong NodeId is refused | done |
| M1.6 | One-shot pairing by invite command (D47) | `lattice`, `latticed`, `lattice-worker`, `lattice-deck` | See [M1.6 pairing](#m16-pairing) | done, then replaced by M2.9 (D53): the deck-side CLI is removed |
| M1.7 | Headless deck core: worker link, session and pane model, create and close client, state subscriptions | `lattice-deck-core` | A `terminal` instance on worker B is created and used from machine A over a LAN | done: link, create/close, subscriptions; checked over a LAN address on one host. Its CLI client is removed (D53) |
| M1.8 | macOS deck: `DeckState` replaces fixtures; terminal widget, input, resize, worker status | `lattice-deck` | Tabs and split panes work. `vim` and `htop` render correctly | done: tabs, splits, terminal viewer, resize, worker status with reconnect; `vim` and `htop` screens checked with a CLI client that D53 removes |
| M1.9 | Model proof: `latticed` restarts mid-session; the instance restores; the deck reconnects and replays from its offset | all | An end-to-end test shows the process and its instance survive. Output is complete, except ranges reported as a gap | done: `an_instance_survives_a_latticed_restart`, now `a_paired_instance_survives_a_latticed_restart` (pairs through the M2.9 flow first) |

### M1.6 pairing

M1 shipped this flow (D47). M2.9 replaces it with the single-owner, one-round-trip flow of [specs/01-pairing.md](specs/01-pairing.md) (D53). The list below records M1.

1. The deck's `+` on the worker rail opens `Add worker`: the command, `Copy`, and the pairing status.
2. The invite carries the deck NodeId, the deck `ip:port`, a 32-byte one-time secret, and an expiry 5 minutes ahead.
3. The worker pins the deck NodeId when it dials. The deck takes the worker NodeId from the TLS handshake.
4. A valid secret: the deck replies `PairOk`; the worker adds the deck to its allowlist and confirms with `PairDone`; only then the deck saves the worker.
5. `latticed` serves only allowlisted decks, on `0.0.0.0:7441`. The allowlist persists in the data dir.

Differences from the full flow in M2.6:

- M1 uses a full-entropy secret inside a pinned TLS session, so it needs no PAKE.
- M1 keeps local files (allowlist, worker list). The signed device list and the content key replace them in M2.6.
- No `lattice unpair` in M1: delete the line from the allowlist file.

Tests: `pair_secret_is_single_use`, `expired_pair_secret_is_denied`, `bad_pair_secret_is_denied`, `invite_code_roundtrips`, `unpaired_deck_cannot_open_a_stream`, `allowlist_survives_latticed_restart`.

### Blocking questions

From [architecture/09-platform-l1.md](architecture/09-platform-l1.md). Settled for M1: NodeId text form (D48), invite code encoding and `lattice unpair` ([specs/01-pairing.md](specs/01-pairing.md)).

- TBD: IPC v1 type codes, TLV tag table, byte order, max frame length?
- TBD: width of `ProcId` on the wire (u32 or u64)?
- TBD: ring capacity per process?
- TBD: sync frame byte order, max frame length, stream id charset?
- TBD: default journal budget per instance?

### Out of scope for M1

Relay, hole punching, PAKE, device list, content keys, iOS deck, WASM runtime for runners and viewers.

## M2 — Relay and real connectivity

Goal: deck and worker behind different NATs connect at once through the relay, then upgrade to direct.

| # | Goal | Crates | Status |
|---|---|---|---|
| M2.1 | Relay codec, token table, relay engine, client registration FSM (sans-IO) | `lattice-relay-proto` | done: codec proptest and fuzz target `relay_decode`; `PUNCH_REQ` dropped until M2.5 |
| M2.2 | Public UDP relay binary. It forwards ciphertext and never decrypts | `lattice-relay` | done: `lattice-relay --key <file> [--listen 0.0.0.0:7400]`; two nodes exchange a packet over localhost |
| M2.3 | Magic socket: relay and direct paths under one virtual address | `lattice-quic` | partial: relay path, virtual addresses, 1200-byte MTU; `connect_via_relay_then_echo_on_a_bi_stream` passes. Replaced by the `Node` of M2.14(b)/(c) (D56). The direct path lands with M2.5, which follows M2.14(b) |
| M2.4 | `PathSelector`: relay first, direct after a probe, back to relay after a direct silence | `lattice-transport` | done, then superseded by D58: never driven by the socket, and its silence rule falls back on every idle link. M2.16 deletes it |
| M2.5 | Hole punching: candidate exchange and punch nonce; the direct path as a second entry under `select`, validated and kept alive by the peer ping (D58) | `lattice-quic` | todo. Follows M2.16 and M2.14(e) |
| M2.6 | Signed device list and content key ([architecture/03-identity-security.md](architecture/03-identity-security.md)); the M1 allowlist and worker list migrate into it. PAKE stays a TBD there | identity crate (new) | todo |
| M2.7 | iOS deck: QR scan, network changes, path switches | `lattice-deck` | todo |
| M2.8 | Per-node home relay (D49): each node registers at its own relay; public address; the dialer registers at the target's relay; several registrations per socket. Relay id pin by trust on first use, `COOKIE` carries `relay_id` (D50) | `lattice-relay-proto`, `lattice-relay`, `lattice-quic`, `lattice-transport` | partial: `COOKIE` carries `relay_id`; `RelayClient` learns, pins and checks it (`ID_MISMATCH_LIMIT`); the magic socket holds the home registration plus one per dialed peer's relay (`add_peer_relay`); `latticed` registers unpinned and writes `relay.id` + `relay.pinned_for`. `latticed` feeds the deck's `Contact` to `add_peer_relay` when it pairs (M2.9). The deck's relay setting and pin landed with M2.13. A node with relay `none` dials a peer's relay through a separate transport until M2.5 |
| M2.9 | Pairing per D53: invite `{deck, Contact, secret}` (before D54) without expiry; one round trip `PairRequest` → `PairOk`; `latticed` pairs and serves `worker/latticed.sock` (`AddDeck`, `ConfigList`, `ConfigGet`); `lattice add-deck` reads the code from stdin; `deck/workers` stores `(NodeId, Contact)` (before D54). Removes `latticed add-deck`, `lattice invite`, `lattice attach`, `lattice probe`, `worker.addr`, the lock files ([specs/01-pairing.md](specs/01-pairing.md)) | `lattice-sync-proto`, `lattice-control`, `lattice-transport`, `lattice-quic`, `lattice-deck-core`, `lattice-deck`, `lattice-worker`, `latticed`, `lattice` | done: invite codec and `Contact` (canonical host moved to `lattice-sync-proto`), `PairingServer`/`serve_pairings` on the deck, `lattice_worker::pair` and `AddDeck` in `latticed`, `worker/decks` merged writes and revocation, `deck/` lock, `lattice add-deck` on stdin. The address form changed with M2.13 (D54). Open: the fuzz target `pair_request_decode` |
| M2.10 | Relay status: registration state, public address, relay RTT from `KEEPALIVE`→`PONG`, RTT levels, link chips `via <relay>`, `Test relay` ([specs/02-connectivity.md](specs/02-connectivity.md) › Relay status) | `lattice-relay-proto`, `lattice-quic`, `lattice-deck` | partial: registration state and relay RTT per registration as data (`QuicTransport::relay_statuses`, `HomeRelayHandle::status`). Todo: the deck UI, `Test relay`, last keepalive age |
| M2.11 | Worker config: `config.toml` with `latticed` as its only writer, live relay reload, the `worker/config` State stream, `lattice config` (`ConfigList`, `ConfigGet`, `ConfigSet`, `ConfigReset`, `ConfigReplace`), the relay prompt and the user services in `install.sh` (specs/10 rules 47–58) ([specs/10-settings.md](specs/10-settings.md) › Worker config) | `lattice-control`, `latticed`, `lattice`, `lattice-quic`, `install.sh` | partial: `config.toml`, the control socket, `lattice config`, relay-to-relay live reload, `install.sh`. The first-contact pin landed with M2.8. Todo: the `worker/config` stream |
| M2.12 | Settings registry, scopes, and the deck Settings tab (desktop and mobile), read-only worker pages from `worker/config`, `app.toml` `[settings]` (D51) | `lattice-deck`, `lattice-deck-ui`, `lattice-app`, `lattice-package` | todo |
| M2.13 | One address form (D54): `Contact` = `udp://<node id>@<host>:<port>`, relay id pinned per relay `host:port`; invite `{contact, secret}`; `deck/workers` lines `<contact> <name>` (M2.9 lines still read); relay first: the deck reads `lattice.connectivity.relay` and `relay_id` from `deck/settings.toml`, registers, and serves invites and links on one transport; the dial rule (a race of a relay probe and a direct QUIC Initial) | `lattice-sync-proto`, `lattice-transport`, `lattice-quic`, `lattice-control`, `lattice-deck-core`, `lattice-deck`, `latticed`, `lattice` | done: `Contact`, `QuicTransport::dial_at` and its race (anonymous relay probe, `DIAL_BUDGET`), `DeckSettings`/`add_pin`/`remove_pin`, the M2.9 pin seed, `DeckNet` in the deck, end-to-end tests `a_relay_worker_pairs_with_a_relay_deck_on_*_and_links`. Open: the `Re-pin` UI for a worker relay (specs/10 rule 31a), unused pin entries, live relay change on the deck |
| M2.14 | Fast recovery (D55) on a sans-IO `Node` over `quinn-proto`, run by one owner task per node (D56) ([architecture/10-netcore.md](architecture/10-netcore.md), [architecture/12-node.md](architecture/12-node.md), [specs/02-connectivity.md](specs/02-connectivity.md) › Fast recovery). Order: (a) FR1: today's `MagicSocket` turns every send error into loss (`send_outcome`), test `socket::tests::a_send_error_is_packet_loss`; lands with the no-lock rule PR. (b) `Node` over `quinn-proto` with a plain UDP socket (direct mode) and its thin tokio owner loop, behind the unchanged `Transport`/`Conn`; handle rules (cancel-safe `read`, close `watch` and drop oneshots, async `set`/`add_peer_relay`, coalesced `network_changed`, pulled transmits); the two-`Node` harness with seeded RNG, connection IDs and `CryptoProvider`; harness test `a_send_error_never_ends_the_connection`. (c) `NetCore` inside `Node`: registrations, routes, suspect and rebind rounds, stall probes, wake detection, ack-eliciting tracking, scenarios S1–S8 and S10–S12 (S11 with `a_busy_sender_recovers_on_the_peers_ack`); one socket per node for both race legs (drop the per-dial transports of M2.13); delete `MagicSocket`, `socket/wait.rs` and the `conn.rs` maps; move `latticed`'s relay pins into `Node`; remove the `quinn` dependency; the network lock exceptions end here. (d) Poke (`Connection::ping`), `Conn::status_changed` (a tokio `watch` inside `lattice-quic`), `Transport::network_changed`, QUIC idle timeout 120 s, stable stateless-reset key. (e) Deck `Link` (up, stalled, lost), the `stalled` glyph and text and the input notice (specs/02-connectivity.md › Link states, Input notice), and macOS `NWPathMonitor` and wake. Unblocked: the canvas and simulator show `stalled`, approved by the owner (design-change.md). Follows M2.16, so `healthy` and the RTT come from pings. In direct mode a connection is a pinged path too (M2.16), so a dead peer shows `stalled` 2–3 s after it fails (10-netcore.md › Contract). iOS events land with M2.7 | `lattice-relay-proto`, `lattice-transport`, `lattice-quic`, `lattice-deck-core`, `lattice-deck`, `latticed` | partial: (a) done in the tree. (b) done in the tree for direct mode: `Node` (`lattice-quic` `src/node`), owner loop (`src/owner.rs`), handles (`src/handle.rs`), the two-`Node` harness (`src/node/harness.rs`, no `RelayEngine` yet) with seeded RNG and connection IDs, the stable stateless-reset key; direct mode (relay `none`) of `QuicTransport` runs on it, relay mode stays on `MagicSocket`. Tests: `a_send_error_never_ends_the_connection`, `a_cancelled_read_keeps_its_bytes`, `repeated_cancelled_reads_leave_one_request`, `a_cancelled_dial_closes_its_connection`, `a_cancelled_open_resets_its_stream`, `close_survives_a_full_command_channel`, `a_clone_close_then_drop_closes_once`, `many_network_changes_reach_the_node_as_one`, `the_last_handle_drop_drains_like_shutdown`, `a_restarted_node_resets_the_old_connection`, `the_same_inputs_give_the_same_outputs`. (c) done: `NetCore` (`lattice-quic` `src/netcore`) inside the `Node` in both modes on one socket (relay probe included), poke by `Connection::ping` (ahead of (d)), async `set`/`add_peer_relay`, `relay_statuses` from a `watch`, `latticed`'s pins in the `Node` keyed by the contact's `host:port` (`RelayPin::Kept`; the deck passes its own, `RelayPin::Given`), a lost race leg's probe stops at once, relay mode takes QUIC only from virtual or dialed addresses with migration off, `quinn`, `MagicSocket` and the per-dial transports deleted, QUIC bit greasing off for the first-byte demux. Tests: the 10-netcore.md invariants and S1–S8, S10–S12 (`netcore` module), harness with `RelayEngine` (`wifi_switch_reregisters_within_one_rtt`, `an_ack_only_send_never_stalls`, `a_poke_pings_every_connection`, `packets_follow_the_cores_latest_route`, `a_relay_outage_recovers_on_the_same_connection`, `a_relay_restart_recovers_on_the_same_connection`, `one_socket_carries_both_race_legs`, `a_cookie_from_an_unprobed_address_is_dropped`, `a_raw_replay_from_another_address_never_moves_a_relay_connection`, `an_accepted_relay_connection_is_tracked`, `a_home_change_publishes_the_statuses_before_its_reply`, proptest `a_send_error_never_yields_a_quinn_error`; `tests/dial_pins.rs`). S11 runs on the quinn-proto fork `vendor/quinn-proto` (D57): a congestion-blocked sender still sends a due ACK with a PING, so `a_busy_sender_recovers_on_the_peers_ack` passes (0.1 s; 6.2 s without the fork); `two_busy_senders_recover_together` bounds the ACK+PING exchange of two blocked peers. (d) done: `LinkStatus` and `Conn::status_changed` in `lattice-transport` (`Err` with the connection's error once it ended; 01-transport.md, Transport trait rule 5), backed in `lattice-quic` by one `watch` per connection that carries `NetCore`'s `healthy` and the end; `Transport::network_changed` on the trait; QUIC idle timeout `SURVIVE_OUTAGE` = 120 s, keep-alive 5 s; poke by `Connection::ping` and the stable stateless-reset key were already in place from (b)/(c) (`a_poke_pings_every_connection`, `a_restarted_node_resets_the_old_connection`). Tests: `a_stall_publishes_unhealthy_then_healthy`, `a_closed_connection_publishes_its_end`, `a_silent_peer_ends_at_survive_outage`, `status_changed_starts_with_the_current_value`, `status_changed_reports_the_end`. A relay ↔ direct path change in the status waits for M2.5 (no direct route yet). Open: the seeded `CryptoProvider` (12-node.md TBD). Done when: the 10-netcore.md and 12-node.md invariants pass, S1–S8 and S10–S12 pass as event-sequence tests, and on a real Mac a Wi-Fi switch keeps a `terminal` pane on the same connection with no reload |
| M2.16 | Peer ping and path selector (D58; [architecture/13-path-control.md](architecture/13-path-control.md)). Order after M2.14(d): (1) M2.16: the ping over the relay path replaces the QUIC-traffic stall check, so `healthy` and the RTT come from pings; (2) M2.14(e): deck `Link` and UI with `stalled`; (3) M2.5: the direct path uses `select`. Scope: `PEER_PING`/`PEER_PONG` `0x30`/`0x31` inside `SEND`/`RECV`, and the first-byte split of the `lattice-relay-proto` codec; one 1 s node tick (pings), relay timers at their own times; per path `rtts[3]`, `missed`, `better`; `healthy` from pings; `PathInfo.rtt` = min of the last 3 samples; `REG_OK` and `NetworkChanged` ping at once; a dead relay path re-registers at once; QUIC keep-alive unchanged at 5 s; `select` as a pure function with unit tests over a path list. Deleted: the D55 stall check (`STALL_SILENCE`, `STALL_IDLE`, `unanswered_since`, `Tick.sent`, ack-eliciting tracking), the stall probes (`STALL_PROBE`, `PROBE_LOSS`, the poke on a relay `PONG`), and `PathSelector` (`crates/lattice-transport/src/path.rs`, `tests/path_sim.rs`) with its idle-fallback bug. A peer has one relay path until M2.5, so end-to-end switching waits for M2.5 | `lattice-relay-proto`, `lattice-quic`, `lattice-transport` | done in the tree: `PeerMsg` and the first-byte split (`lattice-relay-proto` `src/peer.rs`); paths, the 1 s tick, `select` (better rounds on fresh samples), `healthy` and the RTT from pings, a direct connection pinged as a path too (`lattice-quic` `netcore/path.rs`, `netcore/peer.rs`); deleted: the stall check and stall probes (`netcore/stall.rs`, the ack-eliciting tracking in `node/route.rs`), `RelayClient::keepalive_now`, `PathSelector` and `tests/path_sim.rs`. Tests: the 13-path-control.md test plan, proptests `latency_is_known_while_a_path_is_alive`, `no_flapping`, `select_is_pure`, `every_peer_message_roundtrips`; S1–S8, S10–S12 on the new timelines; harness `a_stall_publishes_unhealthy_then_healthy` (stalled within 3 s, healthy with the RTT on recovery). Open: 13-path-control.md › Open questions |
| M2.15 | No-lock migration outside the network (D56), after M2.14(c), in the order of .rules/architecture.md › Lock exceptions: (1) WASM runner, control `Semaphore`/`JoinSet`, `DECK_LOCK` move to single owners (the `tls` `AtomicBool` went with M2.14(c)); (2) cross-task calls become `mpsc` plus `oneshot`; (3) deck pairing gets one owner task; (4) worker files get one owner task; (5) the deck's unbounded channels become bounded `mpsc` | `lattice-wasm`, `lattice-worker`, `latticed`, `lattice-control`, `lattice-deck`, `lattice-quic` | partial: (1) done: `DynRunner::snapshot` takes `&mut self` and `WasmRunner` owns its store (no `Mutex`; `is_dead` reads the guest's dead flag); the control accept loop owns its connection tasks in a `JoinSet` and closes a fifth connection without a reply (no `Semaphore`); `hold_deck_dir` returns the `DirLock` and the deck's `main` keeps it (no `OnceLock`). A runner that traps in its snapshot now fails its instance (`AppsRunner::state_sync` returns the `worker/apps` effects). Tests: `a_runner_that_traps_in_snapshot_is_dead`, `a_snapshot_trap_fails_the_instance`, `extra_connections_close_without_a_reply` (specs/11 Invariant 7), `a_second_deck_on_one_data_dir_is_already_running`. Todo: steps (2)–(5). Done when: clippy `disallowed_types` at `deny` passes on the workspace with only the permanent exceptions |

Done when: losing the direct path falls back to relay without dropping the session. A deck and a worker on different home relays pair and connect. The M1 allowlist migrates into the device list.

## M3 — First coding agent: Claude Code

Goal: a Claude Code process on a worker shows as a TTY or Visual view, with approvals from the deck. Behavior: [specs/05-agents.md](specs/05-agents.md).

1. The deck creates a `coding_agent` instance (D23, D24). TBD: hook event capture, under D26 (restore only from `latticed-proc`).
2. Our own status escape sequence (D17) reports agent state.
3. TTY view embeds the `terminal` widget. Visual view shows plan, diffs, and approvals.
4. Agents overview, run panel, and composer.

- TBD: hook event schema for Claude Code?
- TBD: does a Visual-mode message write into PTY stdin or a side channel?
- TBD: where are "Always" approvals stored, and how are they revoked? D25 rules out shared app data.
- TBD: M3 before M4 means the Claude Code runner ships native behind the `Runner` trait, then ports to WASM in M4. Swap M3 and M4?

## M4 — WASM runtime for runners and viewers

Goal: runners and viewers run as WASM, one sandbox per instance (D25). The `metrics` app proves the model. Design: [architecture/06-apps.md](architecture/06-apps.md).

1. WIT world `lattice:app@1`, `app.toml` manifest, permissions.
2. Worker WASM host behind the `Runner` trait: wasmtime, one `Store` per instance, epoch deadlines, `ResourceLimiter`.
3. Deck app host: wasmtime on macOS. iOS uses an interpreter (decisions.md Q6).
4. View tree to NSH interpreter (D14) and the v1 host widget set.
5. `Series` stream kind for metrics.
6. `metrics` app: an instance with no process. The runner samples CPU, memory, and GPU; the viewer renders charts.
7. `lattice app build`, `lattice app install`, `lattice app reload`.
8. Port Claude Code to WASM, if M3 shipped it native. The `terminal` runner is WASM already (D42).

- TBD: WIT world v1 host widget set and versioning scheme (decisions.md Q7)?
- TBD: wasmtime component model with WASI 0.3 on worker and deck (decisions.md Q8)?
