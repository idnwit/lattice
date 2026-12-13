# 09 — Platform layer 1

Status: legacy reference (pre-greenfield) — archived design reference, not normative. Where this doc conflicts with [../specs/](../specs/), the specs win. Former status: draft
Owns: the layer-1 crate map, skeleton status, contract tests, and open TBDs that block implementation.

## Summary

Layer 1 is the platform foundation: transport, relay, sync wire protocol, worker, and decks (macOS, iOS).
The crate graph lives in `brickie.toml` (D20). Rules: [.rules/architecture.md](../../.rules/architecture.md).
Every crate exists as a skeleton: types, signatures, docs, and commented bodies.
Each unimplemented body carries `#[allow(clippy::todo, reason = "L1 skeleton: …")]`.
Contract tests are `#[ignore = "contract: …"]`. Implementing a body un-ignores its tests (verification.md rule 4).

## Crates

| Crate | Kind | State | Owner spec |
|---|---|---|---|
| `lattice-key` | base | implemented, tested; X25519 image of the node key and the link `tag` (D64 step 2) | 03-identity-security, 16-link-handshake |
| `lattice-state` | base | implemented, tested (ported from `realtime-workspace` `rtf-core`) | 06-apps (State) |
| `lattice-state-macros` | base | implemented, tested (`#[derive(Synced)]`) | 06-apps (State) |
| `lattice-files` | base | implemented, tested (`DirLock`, `write_atomic`, `write_tmp` and `TmpFile`, `read_or_empty`; moved from `lattice-control`). The one atomic write of `config.toml`, `worker/decks`, `worker/packages/`, `deck/workers` and `deck/settings.toml` (M2.15 step 4) | specs/11-control-socket (rules 1–2), specs/10-settings (rule 34), specs/01-pairing (Files) |
| `lattice-proc-wire` | frozen | implemented, tested (frame decoder, TLV fields; split from `lattice-proc-ipc`) | 04-worker (Local IPC) |
| `lattice-proc-ipc` | frozen | implemented, tested (golden v1 fixtures, decode proptest) | 04-worker (Local IPC) |
| `lattice-proc-state` | adapter | implemented, tested (proptest against the heap journal, resume proptest) | 14-proc-state |
| `lattice-app` | contract | implemented, tested (`Dispatch`, `Caller`, tickets; `view`: view-tree vocabulary v0, `Viewer`) | 06-apps (Interface, Runner, Instances) |
| `lattice-app-macros` | base | implemented, tested (`#[interface]`, ported from `realtime-workspace` `#[rtf::interface]`, no drafts) | 06-apps (Interface) |
| `lattice-app-guest` | contract | implemented (ABI v0 guest exports, `export_runner!`, `export_viewer!`); exercised by `lattice-wasm` tests | 06-apps (Runtimes) |
| `lattice-package` | contract | implemented, tested (manifest, package, blake3 verify) | 06-apps (Distribution, Manifest) |
| `lattice-builtin-apps` | contract | implemented, tested (`build.rs` packs `crates/apps/*` with an `app.toml`; embedded packages verify) | 06-apps (Distribution) |
| `lattice-wasm` | adapter | implemented, tested (wasmtime host for runners and viewers; hand-encoded modules; echo through `AppsRunner` in `latticed` tests, terminal runner and viewer wasm = native in `lattice-builtin-apps` tests) | 06-apps (Runtimes) |
| `lattice-app-terminal` (`crates/apps/terminal`) | app | implemented, tested (vt100 emulator; builds for wasm32) | 06-apps, specs/03-sessions |
| `lattice-app-echo` (`crates/apps/echo`) | app | implemented, tested (no process; builds for wasm32) | 06-apps |
| `lattice-transport` | contract | implemented (traits, `PathInfo`, `LinkStatus`; `PathSelector` deleted in M2.16, D58) | 01-transport |
| `lattice-relay-proto` | contract | implemented, tested (codec, token table, engine, client, peer control with signed `CANDIDATES`, link frames and session records: D64 step 2) | 01-transport (Relay wire format), 13-path-control, 16-link-handshake |
| `lattice-sync-proto` | contract | implemented, tested (framing, `StreamId`) | 02-sync (Wire messages) |
| `lattice-link` | adapter | D64 step 1 done: `NetCore` and the virtual addresses, with their tests, moved out of `lattice-quic`. Step 3 on branch `feat/link-step3`: `LinkCore` (link peers, dial flow; inert in production) and `harness::Pipe`. Step 4 on branch `feat/link-step4`: the socket shell `LinkSocket`, which the owner loop of `lattice-quic` uses. Planned: handle, LAN list, paths and punching | 15-link, 10-netcore, 13-path-control |
| `lattice-link-session` | contract | D64 step 3 on branch `feat/link-step3`: Noise_IK on `snow` with its own `CryptoResolver`, `mac1`, `mac2`, cookies, the handshake budget, sessions and the replay window; tested (cacophony vector, cookie, budget proptest, replay window) | 15-link (Crypto crate), 16-link-handshake |
| `lattice-quic` | adapter | direct-only mode and relay mode (relay path) implemented, tested; hole punching and `select` specified (M2.5, D63), code pending | 01-transport (Paths), 13-path-control |
| `lattice-worker` | host | implemented, tested (apps runner with a fake daemon, host end to end over in-memory fakes) | 04-worker, 02-sync |
| `lattice-deck-core` | host | implemented, tested (replica, link over a fake transport); no session or layout model yet | 05-deck, specs/03-sessions |
| `latticed-proc` | bin (frozen) | implemented, tested (end-to-end daemon test, in-place upgrade test) | 04-worker, 14-proc-state |
| `latticed` | bin | implemented (ships no app; WASM package loader and cache) | 04-worker, 06-apps |
| `lattice-relay` | bin | implemented, tested (UDP loop over `RelayEngine`, localhost exchange test) | 08-infrastructure |
| `lattice-deck-ui` | ui | historical NSH; removed in R4 (D67), source under `legacy/` | 05-deck, design-system, specs/03-sessions |
| `lattice-deck` | bin | M1 PoC shell (tabs, splits, `+` menu, app picker, close confirmation, mobile pager); WASM viewers and the view-tree interpreter; links no app crate | 05-deck, specs/03-sessions |
| `lattice` | bin | implemented (`pair`, `config`; requests over the control socket) | specs/01-pairing, specs/10-settings, specs/11-control-socket |

## App instances (D23–D35)

Skeletons follow the instance model: per-instance journals in `latticed-proc`, the apps runner in `lattice-worker`, replicas (`Replica`, in `lattice-app` so any deck-side crate can hold one) fed by `lattice-deck-core`.
The crate graph change (bricks `state`, `state-macros`, `app`, `terminal`) is published in `brickie.toml` and `crates/*/brickie.toml`.

- TBD: journal id encoding of an `iid` (tests assume 8 big-endian bytes)?

## Run the terminal experiment (M1, loopback only)

Deck ⇄ QUIC ⇄ `latticed` (terminal runner) ⇄ `latticed-proc` ⇄ shell, on one machine. No pairing: the worker binds loopback only and accepts any local deck.

| Step | Command |
|---|---|
| 1. Process daemon | `cargo run -p latticed-proc` |
| 2. Worker | `cargo run -p latticed -- --relay none` (listens on `0.0.0.0:7441`) |
| 3a. End-to-end check | `cargo test -p lattice-deck-core --test restart --test relay`: an in-process deck pairs with the real daemons, runs a shell, and survives a `latticed` restart, directly and over a local `lattice-relay` (`lattice probe` was removed by D53) |
| 3b. Deck | `LATTICE_DECK_LIVE=1 cargo run -p lattice-deck`; pick Terminal or Echo, `⌘D` to split, `⌘W` to close |

Restore check: stop `latticed` and start it again. Shells keep running; instances rebuild from their journals.

A deck that disconnects leaves its instances running (persistent by design). On each link-up the deck reattaches them: every instance in `worker/apps` that no pane shows opens in a new tab, in `iid` order ([specs/features/workspaces-sessions.md](../specs/features/workspaces-sessions.md) › Reattach). The user closes a stale one with `⌘W`, as any other pane.

Historical run targets (legacy NSH deck, superseded by D67). The GPUI deck replaces these commands. TBD: the GPUI deck's run, gallery, and iOS simulator commands.

| Target | Command | Notes |
|---|---|---|
| macOS, deck | `cargo run -p lattice-deck` | 1440×900 window. The app activates itself on open |
| macOS, deck, mobile layout | `LATTICE_DECK_LAYOUT=mobile cargo run -p lattice-deck` | 390×844 window |
| macOS, UI gallery (canvas screens) | `cargo run -p lattice-deck-ui --example gallery` | Add `LATTICE_DECK_LAYOUT=mobile` for the phone size |
| macOS, workspace PoC | `LATTICE_GALLERY=poc cargo run -p lattice-deck-ui --example gallery` | `+` menu, `⌘D` / `⌘⇧D` splits with the app picker, `⌘W` with a confirmation |
| iOS simulator | `cd bins/deck && nsh run --target ios --device "iPhone 16 Pro"` | Needs the `nsh` CLI 0.7.0 to match `nsh-core =0.7.0` (the v0.7.0 release `install.sh`; brew installs latest), Xcode, an iOS runtime |

Historical: interactive flows ran on the real platforms with `nsh test nsh.json --target macos|ios`, steps on stdin (`await app.press("role:tab[db-shell]")`, `await app.screenshot("x.png")`).
The iOS test host built QuickJS (nsh tooling, not the product). It needed `BINDGEN_EXTRA_CLANG_ARGS_aarch64_apple_ios_sim="--sysroot=$(xcrun --sdk iphonesimulator --show-sdk-path)"`.

The gallery ran on the platforms the same way: `cd crates/hosts/deck-ui && nsh test nsh.json --target macos`. Its `nsh.json` points `"rust"` at `examples/gallery`, a harness crate (own empty workspace, not a member) that mounts the example's `Gallery` root: the nsh CLI mounts roots from a library only.

NSH 0.7 used window model v2: the host window never showed, so `DeckApp` and `Gallery` declared their own `window()`.
The `nsh` CLI found the root through `nsh.json` (`"root"`) and the crate's `#[native_module]`.

## Implementation order

Bottom-up, one PR per crate or per sans-IO core (architecture.md, Brickie):

1. `lattice-proc-ipc` codec, then `latticed-proc` journal and fan-out, then its poll loop.
2. `lattice-relay-proto` codec, token table, engine, client; then `lattice-relay` loop.
3. `lattice-transport` `PathSelector` (deleted in M2.16; `select` moved to `NetCore`, D58, and runs since M2.5, D63).
4. `lattice-sync-proto` framing.
5. `lattice-quic` `Node`, its owner loop, and `QuicTransport`.
6. `lattice-worker` session and host; `latticed` wiring.
7. `lattice-deck-core` links and model; `lattice-deck` composed `lattice-deck-ui` over `DeckState` (historical NSH; the R4 GPUI deck is in [05-deck.md](05-deck.md)).

## Contract tests

| Crate | Tests |
|---|---|
| `lattice-proc-wire` | `decoder_yields_none_until_a_frame_is_complete`, `decoder_rejects_a_frame_above_one_mib`, `tlv_iter_reports_truncated_field_once`, `fields_read_what_a_payload_wrote` |
| `lattice-proc-ipc` | `every_request_roundtrips`, `unknown_type_decodes_to_none`, `spawn_spec_rejects_empty_argv`, `journal_id_rejects_empty`, `entry_gap_and_error_replies_roundtrip`, `journals_reply_roundtrips`, `golden_v1_requests_decode`, `golden_v1_replies_decode`, `encoder_still_writes_the_golden_bytes`, `unknown_tag_is_ignored`, `random_bytes_never_panic`, `mutated_golden_frames_never_panic`, `frames_survive_any_split` |
| `lattice-proc-state` | `region_matches_the_heap_journal`, `a_region_resumes_from_its_bytes`, `a_full_ring_drops_the_oldest_chunk_and_reads_gap`, `an_out_longer_than_the_ring_keeps_its_tail_at_its_offset`, `trim_drops_history_and_offsets_keep_growing`, `a_damaged_region_does_not_resume`, `a_shm_region_resumes_from_a_second_fd`; the heap journal model keeps `journal_matches_the_history_oracle` |
| `latticed-proc` | `slow_subscriber_never_blocks_the_others`, `an_upgrade_keeps_the_pid_the_journal_and_the_pty`, `a_binary_that_fails_the_layout_check_is_refused`, `the_upgrade_command_skips_an_equal_version_unless_forced`, `a_failed_resume_runs_the_previous_binary_once`, `shell_output_then_exit_code_then_drop`, `cat_echoes_input_and_drop_is_busy_while_it_lives`, `unknown_type_is_unsupported_and_the_connection_stays`, `malformed_frame_closes_only_that_client`, `a_reconnecting_client_finds_the_journal_and_replays_it` |
| `lattice-relay-proto` | `relay_and_quic_split_on_first_byte`, `peer_ping_and_pong_have_their_wire_form`, `a_peer_ping_rides_a_send_to_the_peer_unread`, `keepalive_roundtrips`, `unknown_relay_type_is_rejected_not_panicking`, `send_accepted_only_from_the_tokens_bound_address`, `expired_token_is_refused`, `send_is_forwarded_as_recv_to_the_registered_peer`, `quic_packets_sent_to_the_relay_are_dropped`, `keepalive_every_25_seconds_after_registration`, `send_needs_registration`, `replayed_register_is_dropped`, `stale_register_is_dropped`, `a_replay_after_a_wall_clock_step_back_is_dropped`, `every_message_has_its_spec_layout`, `send_from_another_address_is_dropped`, `a_reg_ok_matching_either_of_the_last_2_nonces_is_accepted`, `a_pong_with_a_new_address_reregisters_at_once`, `client_reregisters_after_sixty_seconds_of_silence`, `an_older_ts_is_a_replay_even_with_a_new_nonce`, `register_without_a_valid_cookie_gets_one_and_changes_nothing`, `a_cookie_is_bound_to_its_address_and_two_buckets`, `a_register_flood_from_one_key_never_blocks_another_node`, `a_flooding_source_is_rate_limited`, `a_cookie_for_the_last_register_is_used_at_once`, `a_full_relay_drops_only_unknown_nodes`, `a_swapped_cookie_breaks_the_signature`, `the_cookie_matches_the_rule_19_vector`, `a_source_over_its_rate_gets_no_reg_ok`, `an_ipv6_slash_48_is_one_source`, `a_full_source_table_evicts_the_idle_most_source`, `a_refused_register_creates_no_source_state`, `a_short_keepalive_gets_no_pong`, `no_reply_is_bigger_than_its_request`, `a_cookie_while_registered_reregisters_at_once`, `a_duplicate_cookie_is_ignored` |
| `lattice-relay` | `two_nodes_exchange_a_packet_through_the_relay`, `relay_key_survives_a_restart` |
| `lattice-sync-proto` | `stream_id_accepts_paths_and_rejects_empty_segments`, `messages_roundtrip_across_split_reads`, `unknown_message_type_is_unsupported_not_fatal` |
| `lattice-quic` | `direct_localhost_echo_on_a_bi_stream`, `wrong_node_id_is_refused`, `non_loopback_bind_is_refused` (in `lattice-link` since D64 step 5), `a_refused_peer_fails_with_refused_instead_of_hanging`; `connect_via_relay_then_echo_on_a_bi_stream`, `connect_without_a_reachable_relay_is_unreachable` (localhost, in-process relay) |
| `lattice-worker` | `worker_stream_ids_roundtrip`, `messages_before_hello_get_an_error`, `subscribe_without_version_resumes_from_full_state`, `instance_action_goes_to_its_runner`, `resume_inside_the_queue_sends_only_missing_deltas`, `resume_older_than_the_queue_gets_full_state`, `create_opens_a_journal_before_it_spawns`, `create_of_an_unknown_app_opens_nothing`, `close_drops_the_journal_only_after_every_exit`, `finish_closes_the_instance_without_a_request`, `replay_rebuilds_state_and_runs_no_effects`, `instances_never_see_each_other`, `replay_commits_deltas_but_drops_effects`, `a_refused_action_rolls_back`, `resumed_runs_once_when_replay_reaches_the_listed_end`, `a_new_instance_and_an_empty_journal_resume_at_once`, `an_instance_action_answers_with_its_reply_or_its_app_error`, `instance_lifecycle_with_a_fake_proc_daemon`, `close_hangs_up_live_processes_and_kill_escalates`, `a_deck_creates_an_instance_and_reads_its_state`, `unpaired_deck_cannot_open_a_stream` |
| `lattice-app` | `delta_out_of_order_asks_for_resync`, `full_state_then_deltas_equal_the_runner_state`, `bad_bytes_ask_for_a_resync_without_a_version`, `app_id_rejects_empty`, `app_id_is_reverse_dns`, `journal_meta_roundtrips`, `a_new_record_starts_with_no_process`, `record_list_roundtrips`, `a_typed_call_round_trips_through_dispatch`, `actions_encode_by_declaration_order_and_bad_bytes_are_refused`, `a_ticket_settles_each_way`, `dropping_the_resolver_settles_unknown`, `bytes_that_do_not_decode_are_a_bad_reply`, `resolving_wakes_the_polling_task`, `variant_names_follow_serde_renames`, `app_error_carries_the_variant_and_its_encoding` |
| `lattice-app-macros` | `expands_action_enum_runner_and_client_in_declaration_order`, `crate_attribute_overrides_the_path`, `method_names_become_upper_camel_variants`, `refuses_bad_reducer_shapes`, `refuses_self_types_other_items_and_a_missing_app_bound` |
| `lattice-app-terminal` | `start_spawns_the_shell_template`, `input_goes_to_the_shell_and_changes_no_state`, `zero_size_is_refused`, `clear_outside_alt_screen_is_a_clean_point`, `shell_exit_finishes_the_instance`, `resumed_nudges_the_pty_of_a_live_shell_only`, `resize_through_the_client_returns_the_size_in_effect` |
| `lattice-deck-core` | `busiest_child_follows_the_token_priority`, `pane_id_parses_tab_dot_pane`, `worker_status_follows_its_link`, `updates_route_to_full_state_and_delta`, `open_link_sends_hello_first_and_reports_the_path`, `a_typed_call_resolves_from_the_worker_reply_and_link_loss_gives_unknown`, `queued_calls_resolve_from_their_action_results`, `link_end_settles_queued_not_connected_and_in_flight_unknown` |

Planned with the first implementation (verification.md scope): proptest for the fan-out (unit tests only so far), Stateright for snapshot and compaction.

## Open questions

Each blocks the body that names it. Do not code past it without an answer (spec-first.md).

- Resolved (D63): candidates go end to end in signed `CANDIDATES` (`0x32`; 13-path-control.md, rules 27, 32); there is no punch nonce.
- TBD: final virtual address scheme (01-transport.md, Paths rule 9: the NodeId-derived one is a placeholder)?
- TBD: signature batches for `Change` (02 says signatures cover batches)?
