# Roadmap

Status: draft
Owns: build order, milestone scope, and exit criteria.
Principles live in [PRINCIPLES.md](PRINCIPLES.md); behavior lives in [specs/](specs/); implementation design lives in [architecture/](architecture/).

This roadmap replaces the pre-greenfield M1–M4 plan, which remains in git history.

## Milestones

```mermaid
flowchart LR
    r1[R1 Transport platform] --> r2[R2 RPC and pairing]
    r2 --> r3[R3 Data-sync platform]
    r3 --> r4[R4 UI platform]
    r4 --> r5[R5 WASM app platform]
    r5 --> r6[R6 First complete PoC]
    r6 --> r9[R9 Terminal app]
    r6 --> r7[R7 Worker stats app]
    r6 --> r8[R8 File manager app]
    r9 -.->|then| r7
    r7 -.->|then| r8
```

| Milestone | Product slice | Status |
|---|---|---|
| R1 | Transport platform | done: authenticated hybrid relay/direct transport and QUIC landed |
| R2 | RPC, streams, and CLI-based pairing | done: RPC, pairing persistence, node runtime, and CLI probe harness landed |
| R3 | Data-sync platform | done: typed state tree, wire codec, owner/replica engines, memory journal boundary, and RPC channel binding landed |
| R4 | UI platform and WASM-generated UI demo | done: view-tree and input contracts, WASM demo runner/viewer, worker app host and service, deck session bridge, and the GPUI deck binary landed |
| R5 | WASM runtime, app runtime, and app SDK | done: WASM engine limits, package provisioning and cache, reconciled instance runtime, guest SDK, the test-only sample pane package, and the deck demo on the worker app runtime landed |
| R6 | First complete deck-relay-worker PoC | done: relay, worker, deck harness, compose environment, projects and sessions, app picker, add-worker, restart proof, instance recovery, and local logs landed |
| R9 | Pane and terminal app | done: pane model, terminal package, GridScreen and emulator, process daemon, client, and worker host wiring, WIT 1.1 and deck 1.1 viewers, GPUI terminal surface, and compose `latticed-proc` landed |
| R7 | Worker stats app | todo (after R9) |
| R8 | File manager app and remaining project operations | todo (after R7) |

R9, R7, and R8 each depend on R6; their order among themselves is priority, not a hard dependency.

## Build rules

1. Build bottom-up: contracts, sans-IO cores, adapters, composition roots, then apps.
2. Keep important protocol decisions out of I/O adapters.
3. Prove each milestone with an end-to-end test before expanding scope.
4. Keep platform capabilities in the lowest layer that can own them.
5. Do not build app-specific features before their platform dependencies.
6. Do not code past a missing or contradictory spec; write or fix the spec first.

## R1 — Transport platform

Goal: authenticated peers exchange datagrams and reliable streams over relay-first connectivity.

Contract stack: [specs/core/01-connectivity.md](specs/core/01-connectivity.md) and [specs/core/02-reliable.md](specs/core/02-reliable.md).

| Step | Scope | Done when |
|---|---|---|
| R1.1 | Link and reliable contracts | Contract types, errors, and mock implementations compile as doctests |
| R1.2 | Relay primitive | Sans-IO client and server implement signed connect, discovery, scoped conn_ids, forwarding, refresh, and opaque payload copying |
| R1.3 | Noise control sessions | `snow` implements pinned-peer control sessions with identity binding, canonical key validation, replay protection, and bounded handshake cost |
| R1.4 | UDP and loopback adapters | The same engine runs over UDP and deterministic loopback links |
| R1.5 | Hybrid peer-link engine | Authenticated control metadata and peer datagrams pass through relay with spoof resistance |
| R1.6 | Hole punching | Direct candidates are exchanged encrypted, probed, validated by authenticated pong, measured, and selected |
| R1.7 | QUIC reliable transport | `quinn-proto` owner-loop streams, datagrams, path-switch events, and peer verification work over `PeerLink` as one non-migrating connection per peer pair |

Exit criteria:

1. Two configured peers connect through a relay with authenticated control sessions.
2. Relay routing uses signed connect, discovery, and connection-scoped conn_ids.
3. A malicious relay cannot read or forge ping, pong, addr-exchange, or metadata plaintext.
4. The peers establish a direct candidate when the loopback NAT model allows it.
5. A reliable stream round-trip succeeds over the selected path.
6. Relayed frames from non-relay endpoints are rejected.
7. The end-to-end tests run without real network access.

Current state: done. Authenticated Noise control sessions, relay registration and discovery, direct candidate exchange and punching, path selection, QUIC streams, integration tests, and hardening regressions pass. The remaining relay conn_id rotation mitigation is an explicit connectivity-spec TBD, not an R1 blocker.

## R2 — RPC, streams, and CLI-based pairing

Goal: nodes expose control and data channels through the RPC model, then pair a deck and worker through CLI-driven manual exchange.

Contract stack: [specs/core/03-rpc.md](specs/core/03-rpc.md), [specs/core/06-system-model.md](specs/core/06-system-model.md), [specs/core/01-connectivity.md](specs/core/01-connectivity.md), and [specs/core/02-reliable.md](specs/core/02-reliable.md).

| Step | Scope | Done when |
|---|---|---|
| R2.1 | RPC call model | One call maps to one reliable stream with correct header, close, reset, and cancellation semantics |
| R2.2 | Framing | Length-prefixed postcard frames enforce bounded frame size and malformed-header reset |
| R2.3 | Named channels | Long-lived streams use channel-ids from the registry, with lifecycle and backpressure inherited from flow control |
| R2.4 | Method namespace | Callable methods are namespaced and unknown methods reset the stream |
| R2.5 | Pairing protocol | Pairing follows the two-manual-copy, versioned-JSON, pin-before-packets, deck-dials-worker model with pinned peers persisted in `config.toml` |
| R2.6 | CLI harness | CLI commands can pair protocol test nodes, inspect state, and drive test connections without needing R6 product binaries |

Exit criteria:

1. A CLI-driven harness pairs one deck identity and one worker identity through one relay.
2. The paired nodes establish an authenticated transport connection.
3. A test RPC round-trip succeeds and cancellation propagates correctly.
4. A named channel survives reconnect within defined limits.
5. Unknown methods, malformed headers, and oversized frames fail as specified.

Current state: done. The `lattice` dev CLI implements pairing, node runtime, relay runtime, and status/echo/stream/channel probes; RPC channel reconnect semantics are fresh-instance semantics per RPC-31, not transparent stream resume.

## R3 — Data-sync platform

Goal: replicated app and node state synchronizes as typed state trees over RPC channels.

Contract stack: [specs/core/04-sync-protocol.md](specs/core/04-sync-protocol.md) and [specs/core/03-rpc.md](specs/core/03-rpc.md).

| Step | Scope | Done when |
|---|---|---|
| R3.1 | Typed state tree | Primitive and versioned domain nodes have precise types, validation, bounds, and pure apply semantics |
| R3.2 | Snapshot and journal model | Consumers can join from snapshots and resume from bounded journal offsets |
| R3.3 | Sans-IO sync engine | Replication logic is deterministic and independent of transport I/O |
| R3.4 | Corruption and desync detection | Gaps, type mismatch, unknown domain versions, and bound violations produce defined desync behavior |
| R3.5 | Storage boundary | Journal ownership sits behind an explicit storage boundary; R3 uses memory-only state and journal storage while durable journal and snapshot writes wait for the worker host spec |
| R3.6 | Sync-over-RPC binding | One RPC channel carries exactly one sync stream using `hello`, `snapshot`, `delta`, and `resync` |

Exit criteria:

1. Two replicas converge after interleaved owner changes in a deterministic test.
2. A disconnected replica resumes from journal-only deltas when its watermark is covered.
3. A replica whose journal window is missed receives a snapshot and converges.
4. Corruption or desync produces the specified `resync` recovery path.
5. The sync core passes invariant and property tests.

Current state: done. `lattice-sync-state`, `lattice-sync-wire`, `lattice-sync-owner`, `lattice-sync-replica`, and `lattice-sync-channel` implement the sync core and RPC binding. Deterministic integration tests cover two-replica convergence, journal resume, snapshot fallback, corruption/resync, reset precedence, transport failure cleanup, and bounded overflow; fixed-seed proptests cover canonical encoding, apply determinism/atomicity, journal eviction/resume, and resync convergence. R3 storage is memory-only behind the owner journal boundary; durable ownership is deferred to the worker host milestone.

The sync core remains transport-agnostic; only the binding in R3.6 knows RPC.

## R4 — UI platform and WASM-generated UI demo

Goal: the deck can render a view tree, deliver input, and host one demo UI produced by WASM.

Contract stack: [specs/core/05-ui-model.md](specs/core/05-ui-model.md), [specs/app_sdk/01-view-tree.md](specs/app_sdk/01-view-tree.md), [specs/app_sdk/02-input-events.md](specs/app_sdk/02-input-events.md), [specs/app_sdk/15-wasm-runtime.md](specs/app_sdk/15-wasm-runtime.md), [specs/app_sdk/11-instance-directory.md](specs/app_sdk/11-instance-directory.md), [specs/app_sdk/13-platform-methods.md](specs/app_sdk/13-platform-methods.md), [specs/app_sdk/14-workspace.md](specs/app_sdk/14-workspace.md), the relevant concrete flows in [specs/ui/](specs/ui/), and [design-system/](design-system/).

| Step | Scope | Done when |
|---|---|---|
| R4.1 | View-tree contract | Views, surfaces, layout data, and updates have precise types |
| R4.2 | Input contract | Keyboard, pointer, focus, and intent events have precise types |
| R4.3 | Deck renderer | A GPUI adapter over `lattice-deck-model` renders the contract without app-specific hacks ([architecture/decisions.md](architecture/decisions.md), D67) |
| R4.4 | Shell frame | Worker rail, worker panel, workspace, tools panel, and status bar use the same model |
| R4.5 | Demo WASM UI | A narrow WIT component-model runtime slice executes a demo module that emits a view tree and handles input |
| R4.6 | UI data bridge | View state updates flow through sync replicas and input intents flow through RPC calls |

Exit criteria:

1. The deck renders a non-trivial demo UI generated by WASM.
2. Input reaches the demo logic as an RPC intent and produces a visible confirmed-state update.
3. The demo uses only public view-tree and input contracts.
4. Empty, loading, offline, failed, and degraded states are represented.
5. The temporary demo host is isolated behind a boundary that R5 can replace.

Reference PoC (non-normative): https://github.com/idnwit/wasm-apps-mvp

Reference PoC mapping. The reference is non-normative; where it differs, Lattice specs apply.

| Reference pattern | Lattice step | Lattice contract |
|---|---|---|
| Split guest model (PT-0004) | R4.5 | Runner guest on the worker, viewer guest on the deck ([specs/app_sdk/15-wasm-runtime.md](specs/app_sdk/15-wasm-runtime.md)) |
| Runtime port (PT-0005) | R4.5 | `lattice-wasm-runtime` port with the wasmtime `lattice-wasm-engine` ([specs/app_sdk/15-wasm-runtime.md](specs/app_sdk/15-wasm-runtime.md)) |
| Minimal delta session (PT-0006) | R4.6 | Lattice sync replica ([specs/core/04-sync-protocol.md](specs/core/04-sync-protocol.md)) |
| Action request and result (PT-0006) | R4.6 | Lattice RPC intents ([specs/core/03-rpc.md](specs/core/03-rpc.md)) |
| Scene to GPUI renderer (PT-0003, `ui-gpui`) | R4.3 | Lattice view tree ([specs/app_sdk/01-view-tree.md](specs/app_sdk/01-view-tree.md)) |

The GPUI deck binary `bins/deck` replaced the NSH harness: it runs the WASM demo over the temporary demo worker ([architecture/05-deck.md](architecture/05-deck.md)).

Current state: done. `lattice-view-tree`, `lattice-input-events`, `lattice-workspace`, `lattice-wasm-runtime`, the wasmtime `lattice-wasm-engine`, the demo runner and viewer guests, the worker app host and app service, the deck model, session, and bridge, and the GPUI renderer `lattice-deck-gpui` are implemented. Proof per exit criterion:

1. `docs/screenshots/r4-2026-12-13-deck-wasm-demo-count-1.png` shows the GPUI deck rendering the WASM demo UI.
2. `crates/hosts/deck-session/tests/e2e_demo.rs` and the `bins/deck` click test drive input through an RPC intent to a confirmed count of 1.
3. The demo guests use only the public view-tree and input contracts.
4. Deck-model and GPUI tests cover empty, loading, absent, unavailable, incompatible, failed, stale, and offline panes; `docs/screenshots/r4-2026-12-13-deck-wasm-demo-offline.png` shows a real lost link.
5. `bins/deck/src/demo_worker.rs` is the temporary demo host; the deck reaches it only through `connect()`, and R5/R6 replace it.

## R5 — WASM runtime, app runtime, and app SDK

Goal: features run as isolated WASM apps on a stable extension platform.

Contract stack: [specs/app_sdk/](specs/app_sdk/).

| Step | Scope | Done when |
|---|---|---|
| R5.1 | WASM runtime | The host runs WIT component-model modules with memory, time, and execution limits |
| R5.2 | Package provisioning | Built-in package metadata, versioning, provenance, transfer, cache, and selection follow the provisioning contract |
| R5.3 | App runtime | Instances have lifecycle, ownership, activation, reconciliation, cardinality, and failure isolation |
| R5.4 | Instance modes and directory | Pane, project, worker, and extension-only instances follow the mode and discovery contracts |
| R5.5 | Capability grant path | The host refuses manifest capability sections and ungranted imports fail-closed; concrete capability adapters move to R7–R9 |
| R5.6 | Runner and viewer SDK | App authors use one typed WIT-only SDK on `wasm32-unknown-unknown`, with no WASI imports per WR-22, for worker logic and deck UI |
| R5.7 | Surface and focus composition | Deck chrome, app surfaces, extensions, and focus visibility compose through declared contracts |
| R5.8 | Sample test package | A test-only pane-mode package, never embedded in a shipping deck, exercises the complete SDK boundary without opening third-party install scope |

Exit criteria:

1. A sample pane-mode WASM app starts through `instance.create` in a project the worker knows, renders UI, handles input, and stops cleanly on `instance.close` or when its last placement closes.
2. A crashing app cannot crash the worker, deck, or another app.
3. The sample app declares and uses no capabilities, and none are granted.
4. The R4 demo moves from the temporary host onto this runtime.
5. Package transfer and cache behavior match the provisioning contract.

Scoped instances, such as the worker-mode demo, stop only with worker shutdown in R5, per IM-26 of [specs/app_sdk/00-instance-modes.md](specs/app_sdk/00-instance-modes.md).
R5 creates pane-mode instances through RPC only; the pane-mode app picker UI is deferred to R6.
R5 has no project records, so R5 tests seed a fixture project in the worker's project set, and `instance.create` validates against that set; R6.8 replaces the fixture with real project records.

Current state: done. `lattice-app-runtime` composes `lattice-package-service` provisioning with `lattice-app-host` reconciliation and `lattice-app-service`; the test-only `dev.lattice.sample` package uses only `lattice-app-guest`. Proof per exit criterion:

1. `crates/hosts/app-runtime/tests/e2e.rs` `sample_pane_instance_creates_renders_handles_input_and_closes` creates the sample through `instance.create`, renders it in a deck session, answers input with `IntentResult::ok` and a re-render, and on `instance.close` removes the record, retires the stream, and finishes the drivers. `crates/hosts/app-runtime/tests/workspace.rs` `detaching_the_last_placement_stops_the_pane_instance` closes the sample through `workspace.placement.detach` (IM-12, WSPC-14): the record and stream retire, the drivers finish, and the package stays.
2. `crates/hosts/app-runtime/tests/crash.rs` fails a looping, memory-growing, or panicking sample intent after `MAX_CONSECUTIVE_RUNNER_FAILURES` while the demo keeps answering, and a sample viewer trap fails only its placement; `crates/hosts/app-host/tests/crash_isolation.rs` and `crates/hosts/deck-session/tests/viewer_trap.rs` cover the host and deck halves.
3. `crates/apps/sample/package/tests/capabilities.rs` refuses every MF-15 section added to the sample manifest; `crates/hosts/app-runtime/tests/provisioning.rs` `a_runner_importing_an_ungranted_capability_never_runs` proves WR-19 and WA-2 through the runtime, and `a_canonical_manifest_carrying_a_capability_section_is_refused` shows the canonical manifest cannot carry one; `crates/apps/sample/package/tests/dependencies.rs` proves the guests depend only on the SDK and no shipping deck reaches the sample.
4. `bins/deck` runs the demo through `WorkerRuntime` provisioning and reconciliation on `CANONICAL_PACKAGE_ID`; `a_click_on_increment_reaches_the_worker_and_shows_count_1` passes, `crates/hosts/app-runtime/tests/e2e.rs` `provisioning_reconciles_the_demo_singleton_on_its_canonical_package` checks the singleton, and `docs/screenshots/r5-2026-12-14-deck-runtime-demo-count-1.png` shows it.
5. `crates/hosts/package-service/tests/e2e.rs` covers PP-13 with PP-9, PP-14, PP-23, PP-24, and PP-50; `crates/hosts/package-cache/tests/fs.rs` `cache_survives_reopen` covers PP-9; `crates/app-sdk/package/src/tests.rs` `higher_version_wins` covers PP-19; `crates/hosts/deck-session/tests/e2e_demo.rs` covers deck viewer fetches; `crates/hosts/app-runtime/tests/provisioning.rs` repeats PP-19 and PP-9 with PP-13 through the runtime.

## R6 — First complete deck-relay-worker PoC

Goal: one complete product slice proves the platform end to end.

Contract stack: [specs/operations/04-relay.md](specs/operations/04-relay.md), [specs/operations/05-latticed.md](specs/operations/05-latticed.md), [specs/operations/02-logs.md](specs/operations/02-logs.md), [specs/operations/06-deck.md](specs/operations/06-deck.md), [specs/core/06-system-model.md](specs/core/06-system-model.md), [specs/core/07-pairing.md](specs/core/07-pairing.md), [specs/core/07-pairing-config.md](specs/core/07-pairing-config.md), [specs/app_sdk/00-instance-modes.md](specs/app_sdk/00-instance-modes.md), [specs/app_sdk/00-instance-rpc.md](specs/app_sdk/00-instance-rpc.md), [specs/app_sdk/04-fs-roots.md](specs/app_sdk/04-fs-roots.md), [specs/app_sdk/11-instance-directory.md](specs/app_sdk/11-instance-directory.md), [specs/app_sdk/11-instance-recovery.md](specs/app_sdk/11-instance-recovery.md), [specs/app_sdk/14-project.md](specs/app_sdk/14-project.md), [specs/app_sdk/14-project-rpc.md](specs/app_sdk/14-project-rpc.md), [specs/app_sdk/14-workspace.md](specs/app_sdk/14-workspace.md), [specs/app_sdk/14-workspace-rpc.md](specs/app_sdk/14-workspace-rpc.md), [specs/app_sdk/14-workspace-store.md](specs/app_sdk/14-workspace-store.md), [specs/apps/00-demo.md](specs/apps/00-demo.md), [specs/ui/01-workspace.md](specs/ui/01-workspace.md), [specs/ui/06-reconnect.md](specs/ui/06-reconnect.md), [specs/ui/07-projects.md](specs/ui/07-projects.md), [specs/ui/08-app-picker.md](specs/ui/08-app-picker.md), [specs/ui/09-add-worker.md](specs/ui/09-add-worker.md), and [architecture/17-dev-compose.md](architecture/17-dev-compose.md).

| Step | Scope | Done when |
|---|---|---|
| R6.1 | Relay binary | A relay runs with configuration, structured logs, and bounded state |
| R6.2 | Worker binary | A worker runs transport, RPC, sync, and app runtime services |
| R6.3 | Deck harness | A Linux deck harness runs pairing, transport, RPC, sync, UI shell, app hosting, and a pane-mode app picker, with screenshot capture available for GUI verification |
| R6.4 | Compose development environment | Relay, worker, and Linux deck harness run in Docker Compose, with host `target/` build artifacts mounted into the nodes |
| R6.5 | Demo app package | One demo app exercises UI, RPC, sync, and runtime isolation |
| R6.6 | Restart proof | Deck, `latticed`, and relay restarts reconnect cleanly; sessions, tabs, and pane placements survive a `latticed` restart per the workspace store spec, instances restart with the same `iid` per the instance recovery spec, and committed app state resets in R6 while snapshot/delta/resync behavior remains correct |
| R6.7 | Local diagnostics | Structured logs persist locally, survive restart, and are retrievable within the system-model scope |
| R6.8 | Projects and sessions | The worker owns project records and `/projects`; `project.create` and project-bound `workspace.session.create` work; the deck has project and session screens beside the pane-mode app picker |

Exit criteria:

1. A fresh setup starts relay, worker, and deck locally.
2. The deck and worker pair successfully through the relay.
3. The connection reaches a visible connected state in the deck.
4. The demo app opens and responds to input.
5. Restarting the deck, `latticed`, or relay does not corrupt the session, channels, or sync replicas.
6. The user creates a project on the worker, creates a session in it, and opens an app in that session.

R6.8 follows [specs/app_sdk/14-project.md](specs/app_sdk/14-project.md), [specs/app_sdk/14-workspace.md](specs/app_sdk/14-workspace.md), and [specs/app_sdk/00-instance-rpc.md](specs/app_sdk/00-instance-rpc.md).
An app opened in a session binds that session's project.
The project and session screens are the worker-panel tree of [specs/ui/07-projects.md](specs/ui/07-projects.md), and pairing UX is [specs/ui/09-add-worker.md](specs/ui/09-add-worker.md).
The configured worker roots of FS-10 are the worker user's home directory plus `[worker] project_roots` per [specs/app_sdk/04-fs-roots.md](specs/app_sdk/04-fs-roots.md).
The R6 app picker follows [specs/ui/08-app-picker.md](specs/ui/08-app-picker.md): it always creates a new pane-mode instance and offers the test-only sample app `dev.lattice.sample` only in the local Docker test setup; a shipping deck never offers the sample.

This milestone proves connectivity first. It does not require the terminal, file manager, or worker stats apps.

Current state: done. The relay (`bins/relay`), worker (`bins/latticed`), GPUI deck (`bins/deck` with `lattice-deck-gpui`, `lattice-deck-session`, and `lattice-deck-model`), and worker app runtime landed with projects, durable workspace and instance recovery, sessions, the app picker, add-worker, and local structured logs. Proof per exit criterion:

1. The R6 compose stack was verified end to end with the CLI pairing sequence, relay/worker clean start and stop, and persisted lifecycle logs; automated assertions now live in the Rust suites below and compose is the manual UI lab of [architecture/17-dev-compose.md](architecture/17-dev-compose.md). `bins/deck/src/tests.rs` `zero_pinned_workers_start_and_open_the_add_worker_dialog` and `multiple_pins_default_to_the_first_pinned_worker_active` cover deck startup with zero and multiple pins.
2. Compose pairing pins both roles with `[relay] addr` and direct and relayed worker chains (DC-11 to DC-14, DC-20 to DC-23), and the worker start line carries `"relay":true` (DC-28). `crates/hosts/node/tests/configured_relay.rs` `a_configured_relay_receives_registration_and_an_absent_one_none`, `crates/net/impls/link/hybrid-engine/src/engine/tests.rs` `relay_mediated_noise_handshake_delivers_authenticated_payload` and `relay_network_change_reconnects_rediscovers_and_rehandshakes`, and `crates/net/impls/link/hybrid/tests/quic_real_link.rs` `relayed_authenticated_hybrid_link_carries_quic_handshake_and_echo` cover relay registration and relayed pairing.
3. `bins/deck/src/tests/node.rs` `the_deck_over_a_node_pair_renders_the_demo_and_round_trips_an_increment` waits until the title-bar link follows the node's measured status as `LinkState::Connected` and renders the direct path; `crates/hosts/deck-session/tests/session.rs` `initial_platform_subscriptions_ingest_workspace_and_projects` covers the replicated `/instances`, `/workspace`, and `/projects` state behind it.
4. `bins/deck/src/tests.rs` `a_click_on_increment_reaches_the_worker_and_shows_count_1` and `the_worker_pulls_the_embedded_demo_package_from_the_deck` cover the demo; `bins/deck/src/tests/node.rs` `the_deck_over_a_node_pair_renders_the_demo_and_round_trips_an_increment` round-trips an input over a node pair; `bins/deck/src/tests/app_picker.rs` `demo_worker_picker_creates_renders_and_closes_sample_instance` covers opening the sample from the picker under `--features test-apps`; `crates/hosts/app-runtime/tests/e2e.rs` `sample_pane_instance_creates_renders_handles_input_and_closes` and `provisioning_reconciles_the_demo_singleton_on_its_canonical_package` cover runtime create, input, and close; `crates/hosts/app-runtime/tests/crash.rs` covers sample crash isolation.
5. `bins/latticed/tests/serve.rs` `a_paired_deck_works_in_a_project_and_sees_a_reset_after_restart` restarts `latticed`, observes fresh `/projects` and `/instances` incarnations, and sees the pane instance restore its `iid`. `crates/hosts/app-runtime/tests/workspace_store.rs` `the_workspace_tree_survives_a_restart` and `crates/hosts/app-runtime/tests/instance_recovery.rs` `a_restarted_pane_instance_keeps_its_iid_and_resets_state` prove session, tab, and placement durability and instance `iid` stability with reset app state. `bins/deck/src/tests/node.rs` `a_killed_connection_shows_offline_and_the_redial_rebuilds_the_session`, `bins/deck/src/tests.rs` `closing_one_worker_connection_keeps_the_other_and_rebinds_after_redial`, and `crates/hosts/deck-session/tests/session.rs` `rebind_reopens_platform_streams_and_resumes_retained_replicas` cover deck reconnection and retained replicas. Relay restart and failover are covered by `crates/net/impls/link/hybrid-engine/src/engine/tests.rs` `relay_network_change_reconnects_rediscovers_and_rehandshakes` and `relay_death_fails_over_and_migrates_to_learned_direct_chain`, and by `crates/net/impls/link/hybrid/tests/e2e_loopback.rs` `relayed_pair_learns_direct_candidates_and_migrates_to_direct`.
6. Worker project, session, and pane creation are covered by `crates/hosts/app-runtime/tests/projects.rs` `a_folder_beneath_a_root_creates_a_project`, `a_duplicate_name_is_rejected_byte_exact`, and `a_created_project_survives_a_restart`, and by `bins/latticed/tests/serve.rs` `a_paired_deck_works_in_a_project_and_sees_a_reset_after_restart`. Deck project creation is covered by `bins/deck/src/tests/projects.rs` `valid_create_sends_typed_request_and_closes_on_ok_without_optimistic_row` and `demo_worker_project_row_appears_only_after_confirmed_projects_update`; session creation and selection by `bins/deck/src/tests/sessions.rs` `session_create_sends_typed_request_and_waits_for_confirmed_workspace`, `demo_worker_session_create_confirms_untitled_row_and_selection`, and `host_selection_and_tab_inputs_update_device_local_frame_state`; picker creation by `bins/deck/src/tests/app_picker.rs` `new_tab_picker_create_walks_confirmed_replicas_in_order`, `existing_tab_picker_create_skips_tab_creation`, and `demo_worker_picker_creates_renders_and_closes_sample_instance` (with `--features test-apps`) plus `crates/hosts/deck-session/tests/create.rs` `new_tab_creation_creates_tab_between_and_waits_for_confirmation` and `existing_tab_creation_skips_tab_create_and_confirms_in_order`. `crates/hosts/deck-gpui/src/tests/projects.rs` and `crates/hosts/deck-gpui/src/tests/app_picker.rs` cover the rendered tree, dialogs, selection, tabs, picker, keyboard focus, and ARIA semantics.

Local diagnostics (R6.7): `crates/log/src/tests.rs` `logs_survive_a_restart_of_the_pipeline`, rotation, and permission tests cover `lattice-log`; `bins/latticed/tests/cli.rs` `a_stop_signal_exits_zero_with_a_flushed_log` covers worker log flush; `bins/deck/src/tests/logging_tests.rs` `deck_logging_events_codes_and_redaction` covers deck logging and redaction; `docker/dev.sh logs <service>` retrieves persisted local JSON lines. Remote worker-log retrieval remains post-R6 (SM-23, [specs/operations/02-logs.md](specs/operations/02-logs.md), POC-DECISIONS O3). Screenshot capture is available through the ignored `headless_capture` tests in `bins/deck/src/tests.rs` and `crates/hosts/deck-gpui/src/tests.rs`, `bins/deck/capture.sh`, and the manual compose UI lab (`scrot` on the deck Xvfb, DC-18).

Owner-open items and interim R6 defaults remain: session creation and selection defaults PS-39, PS-40, PS-52, PS-53, and PS-54 are interim pending confirmation (Inbox `r6-session-creation`); creation response-loss correlation and the AP-11 unknown-outcome and rejected-tab-creation close questions are open (Inbox `r6-create-correlation`), with the R6 sequencer using conservative no-retry, no-id-guess behavior; UI copy TBDs remain open.

## R9 — Pane and terminal app

Goal: pane instances gain the terminal app, completing the core shell workflow.

R9 follows R6 directly and builds on R6.8 project records: a terminal opened in a session binds that session's project and starts in its folder per PR-10 of [specs/app_sdk/03-process.md](specs/app_sdk/03-process.md).

Contract stack: [specs/core/06-system-model.md](specs/core/06-system-model.md), [specs/app_sdk/00-instance-modes.md](specs/app_sdk/00-instance-modes.md), [specs/app_sdk/03-process.md](specs/app_sdk/03-process.md), [specs/app_sdk/07-settings.md](specs/app_sdk/07-settings.md), [specs/apps/01-terminal-shell.md](specs/apps/01-terminal-shell.md), and [specs/apps/01-terminal-gridscreen.md](specs/apps/01-terminal-gridscreen.md).

| Step | Scope | Done when |
|---|---|---|
| R9.1 | Pane instance model | done: pane activation, focus, reconciliation, and cardinality follow the app SDK contract |
| R9.2 | Process capability | done: the worker owns process spawning, input, resize, exit, and lifecycle events |
| R9.3 | Restart matrix | done: `latticed-proc`, `latticed`, runner, and worker restart behavior matches the specs without runner-private scrollback recovery |
| R9.4 | Sync journal resume | done: `GridScreen` state resumes through snapshot or bounded journal replay per sync |
| R9.5 | Terminal grid model | done: grid state, `GridPatch` operations, scrollback boundary, and cursor semantics are deterministic |
| R9.6 | Terminal app | done: the terminal app composes process, grid, input, settings, and viewer contracts |
| R9.7 | Shell workflow | done: panes host shells with correct input, output, resize, and close behavior |

Exit criteria:

1. The user opens a shell in a pane on a connected worker.
2. Interactive shell input and output work end to end.
3. Resize and close propagate correctly.
4. Restart and reconnect behavior matches the terminal, process, and system-model specs.
5. A terminal workload such as a full-screen TUI renders without contract violations.

Current state: done. On main, the pane model, built-in `dev.lattice.terminal` package, `lattice-terminal-grid`, `lattice-terminal-emulator`, the process wire, IPC, state, and sys crates plus the `latticed-proc` daemon, WIT 1.1 capability plumbing and manifest validation, the terminal runner and viewer guests, deck 1.1 viewer host/query/effects/settings wiring, the embedded terminal package and picker entry, and GPUI terminal rendering and input routing landed. The process client, daemon server library, and host crates, app-host and app-runtime daemon wiring, journal replay and restart/close/kill/detach/finish/placement-prune tests, and Docker Compose `latticed-proc` startup landed. Proof per exit criterion:

1. `crates/hosts/app-runtime/tests/process_wiring.rs` `terminal_runs_through_daemon_events_input_resize_and_exit_prunes_placement` creates the terminal pane through `instance.create` on a connected worker, and `bins/deck/src/tests/app_picker.rs` `shipping_picker_entry_creates_a_terminal_instance` plus `bins/deck/src/tests.rs` `the_worker_pulls_the_embedded_terminal_package_from_the_deck` cover picker creation and package pull.
2. `process_wiring.rs` drives paste input and PTY output through daemon process events into committed terminal state, and `crates/hosts/deck-gpui/src/tests/terminal.rs` covers key, paste, mouse, wheel, and focus routing (`terminal_widget_renders_focuses_and_emits_resize_before_later_input`, `terminal_keys_map_names_unicode_modifiers_and_repeat`); `crates/hosts/deck-session/tests/terminal_viewer.rs` `terminal_package_compiles_delivers_settings_and_renders_v1_terminal` renders the committed terminal state through the 1.1.0 viewer path.
3. `process_wiring.rs` covers resize, shell exit placement pruning, explicit close, kill, and last-placement detach; `crates/hosts/workspace-owner/src/tests.rs` `remove_placements_prunes_every_reference_in_one_batch` covers placement pruning; `crates/hosts/app-host/tests/reconcile.rs` `im12_pane_instances_close_with_their_last_placement_and_keep_their_package` covers pane reconciliation and cardinality; and `crates/hosts/deck-gpui/src/tests/terminal.rs` covers measured resize and window resize.
4. `process_wiring.rs` covers exact replay (`journal_replay_restores_exact_terminal_state_after_worker_restart`), trimmed replay to `degraded` (`trimmed_journal_replay_enters_degraded_after_running`), template mismatch (`replay_template_mismatch_fails_the_restored_instance`), and daemon loss (`process_daemon_loss_fails_process_instances_without_respawn`). `crates/hosts/proc/host/tests/replay.rs` and `snapshot.rs` cover replay mapping and snapshot races; `crates/hosts/app-host/tests/transactions.rs` `process_runner_trap_recovers_from_fresh_journal_replay_keeping_stream` covers live runner crash replay; `bins/latticed/tests/cli.rs` `a_missing_process_daemon_is_latticed_proc` covers startup failure; `crates/hosts/deck-session/tests/session.rs` `rebind_reopens_platform_streams_and_resumes_retained_replicas` covers retained sync replicas; `crates/apps/terminal-grid/tests/grid.rs` `domain_type_contract_and_registration` registers `GridScreen`; and `crates/sync/replica/tests/resync_converges.rs` `journal_resume_converges_without_snapshot` covers bounded journal resume.
5. `crates/apps/terminal-emulator/tests/screen.rs` `full_screen_tui_script_renders_alt_and_status_line` covers full-screen output; `crates/apps/terminal-grid/tests/grid.rs` and `proptests.rs` cover canonical snapshots, patches, scroll cost, wide cells, and diff oracles; the `crates/apps/terminal-emulator/tests/` chunk, input, publication, scrollback, and proptests files cover chunk invariance, input encodings, publication holds, scrollback, and bounded state; `crates/hosts/deck-gpui/src/describe/terminal_tests.rs` and `crates/hosts/deck-gpui/src/view/terminal_input_tests.rs` cover widget description and input translation.

Supporting R9 proof: `crates/apps/terminal/package/tests/package_artifact.rs` validates the authored manifest, committed package, and 1.1.0 compile; `crates/app-sdk/package/src/tests.rs`, `crates/app-sdk/package-build/src/tests.rs`, `crates/app-sdk/guest/src/tests.rs`, and `crates/app-sdk/wasm-runtime/src/tests.rs` cover manifest v1.1 fields, spawn/settings/query validation, and guest glue; `crates/hosts/wasm-engine/tests/capabilities_v1_1.rs` covers 1.1.0 grants, process host calls, settings/effects/query, and replay; `crates/hosts/deck-bridge/src/tests.rs` and `crates/hosts/deck-session/tests/viewer_query.rs` cover settings delivery, effect dispatch, query lifecycle, and failure policy; `crates/hosts/proc/state/tests/state.rs`, `crates/hosts/proc/ipc/tests/golden_v1.rs`, the `bins/latticed-proc/tests/` CLI, protocol, and process files, and `crates/hosts/proc/client/tests/client.rs` cover journals, golden IPC, daemon CLI, protocol, PTY processes, and client behavior; `crates/hosts/app-host/tests/transactions.rs` and `crates/hosts/app-runtime/tests/process_wiring.rs` cover query/process transactions, close/kill/finish, stalled input, and placement pruning.

R9 scoped deferrals remain explicit: D60 shared-memory/`execve` in-place `latticed-proc` upgrade (LP-4, LP-9), post-R9 user-service registration and supervision (IU-20 to IU-28, LD-31), terminal copy selection and the interactive `write_clipboard` copy path (EF-29, EF-30), the settings screen and deck-local setting override writer (ST-35, ST-36), terminal emulator checkpointing (terminal shell rule 6, PR-55), the macOS process adapter (LP-2), and remote worker-log retrieval (SM-23). Live runner crash replay is covered by `crates/hosts/app-host/tests/transactions.rs` and `crates/hosts/app-runtime/tests/process_wiring.rs`. The Docker Compose UI lab (`docker/dev.sh`) is the manual agent gate and was not exercised interactively in this environment; automated Rust suites above are the R9 proof. The worker service starts `latticed-proc serve` before `latticed`.

## R7 — Worker stats app

Goal: the worker app surface gains its first useful operational app.

Contract stack: [specs/app_sdk/00-instance-modes.md](specs/app_sdk/00-instance-modes.md), [specs/app_sdk/16-metrics.md](specs/app_sdk/16-metrics.md), [specs/app_sdk/16-metrics-encoding.md](specs/app_sdk/16-metrics-encoding.md), and [specs/apps/06-worker-stats.md](specs/apps/06-worker-stats.md).

The v1 metric set is CPU per logical CPU, memory and swap, disk usage per mount, and load average. The worker samples every 5 s and keeps 1 h (720 samples) in memory only. Readings go stale after 3 missed samples (20 s without a newer sample). Linux workers only; non-Linux workers show the unsupported state.

| Step | Scope | Done when |
|---|---|---|
| R7.1 | Metrics spec | done: metric set, retention, staleness, and app behavior are specified in the contract stack |
| R7.2 | Worker instance model | Worker-level activation and cardinality follow the app SDK contract |
| R7.3 | Metrics capability | The worker exposes the specified metrics through a typed interface |
| R7.4 | Metrics synchronization | Metrics replicate as typed sync state or versioned domain nodes |
| R7.5 | Worker stats viewer | The deck renders current worker metrics; every disk mount is listed in an expandable disk section |
| R7.6 | Degraded states | Missing, partial, and truncated metrics are visible without silent failure |

Exit criteria:

1. The user opens worker stats for a connected worker.
2. Metrics update live without blocking other apps.
3. Missing and truncated readings are visible after a reconnect.
4. Exact metric coverage matches the app spec, including every disk mount.

Open spec question that gates R7.3: the ABI path from `/metrics` to the viewer. The `statvfs` grant scope is settled in MX-49 and PERM-17 of [specs/app_sdk/15-wasm-runtime-capabilities.md](specs/app_sdk/15-wasm-runtime-capabilities.md).

## R8 — File manager app and remaining project operations

Goal: project-scoped instances gain file browsing and management.

Contract stack: [specs/app_sdk/00-instance-modes.md](specs/app_sdk/00-instance-modes.md), [specs/app_sdk/14-project.md](specs/app_sdk/14-project.md), [specs/app_sdk/04-fs.md](specs/app_sdk/04-fs.md), [specs/app_sdk/05-app-state.md](specs/app_sdk/05-app-state.md), [specs/apps/03-files-manager.md](specs/apps/03-files-manager.md), and [specs/apps/04-file-viewer.md](specs/apps/04-file-viewer.md).

| Step | Scope | Done when |
|---|---|---|
| R8.1 | Remaining project operations | Project removal and any further project operations follow the project spec; creation and listing landed in R6.8 |
| R8.2 | Project instance model | Project activation, binding, reconciliation, and cardinality follow the app SDK contract |
| R8.3 | Filesystem capability | Apps use explicit file methods, paths, references, and errors |
| R8.4 | File manager app | The app browses project state through the SDK only |
| R8.5 | File viewer integration | Files open through the specified extension/open-with resolution in a viewer surface |
| R8.6 | Mutation operations | Create, rename, move, delete, or write operations follow the app spec and return typed errors |

Exit criteria:

1. The user opens a project and browses its file tree.
2. The user opens a file in a viewer surface.
3. Spec-defined file operations succeed or return typed errors.
4. Paths outside the project boundary are rejected.

The first R8 slice is the read-only `dev.lattice.files` tree in `@ext/tools` using `lattice:app@1.2.0` `fs-read`; file viewer opening (`R8.5`), `app-state` persistence (API `1.4.0`), and mutation operations (`R8.6`) follow in later slices.

## Principle-alignment follow-ups

Spec-first updates aligned to [PRINCIPLES.md](PRINCIPLES.md) beyond the landed R1–R6 and R9 slices:

| Area | Spec rule | Status |
|---|---|---|
| Connectivity | `CX-42`, `RL-7` in [specs/core/01-connectivity.md](specs/core/01-connectivity.md) | done: `HybridEngine::unpin` and `QuicCore::sync_pins` close active control sessions and QUIC connections and stop re-dialing |
| Worker daemon | `LD-29` in [specs/operations/05-latticed.md](specs/operations/05-latticed.md) | done: `WorkerRuntime` reconnects to `latticed-proc` with bounded backoff and rebuilds runners from surviving journals before failing instances |
| WASM viewer settings & query | `WR-68` in [specs/app_sdk/15-wasm-runtime.md](specs/app_sdk/15-wasm-runtime.md) | done: `ViewerGrants` requires `[settings.*]` for `settings-host` and `queries` for `query-host` |
| WASM API `1.4.0` capabilities | `EF-27` ([specs/app_sdk/08-effects.md](specs/app_sdk/08-effects.md)), `AS-9` ([specs/app_sdk/05-app-state.md](specs/app_sdk/05-app-state.md)), `PT-32` ([specs/app_sdk/06-ports.md](specs/app_sdk/06-ports.md)) | todo: add `1.4.0` manifest declarations for `effects-host`, `app-state` `fs` directories (replacing dropped KV), and worker loopback `ports` forwarding; `1.1.0`–`1.3.0` stay frozen per `MF-29` |
| Deck input and confirm | `IN-3` in [specs/ui/02-input.md](specs/ui/02-input.md), `WS-19` in [specs/ui/01-workspace.md](specs/ui/01-workspace.md) | done: configurable Linux/Windows fallback chords (`Ctrl+Shift` / `Ctrl+Alt+Shift` defaults) and explicit `⌘⇧W` confirmation overlay landed in `lattice-deck-gpui` (guarded until later-slice tab force-kill RPC lands) |
| Deck CLI `--version` | `DK-21` in [specs/operations/06-deck.md](specs/operations/06-deck.md) | done: two-field `lattice-deck <version>` output verified |
| Installer script | `IU-10`, `IU-18` in [specs/operations/01-install-update.md](specs/operations/01-install-update.md) | todo: `install.sh` is not yet in the repository; enforce strict `404` fail and `lattice-deck --version` check when `install.sh` lands |

## Open questions

- TBD: which parts of install, update, and service management enter after the Docker Compose development PoC?
- TBD: which operations-log viewer or remote retrieval slice follows R6?
- TBD: when does iOS support enter the roadmap?
- TBD: when do coding-agent and port-forwarding apps enter after the terminal app?
- TBD: when does Noise anti-DoS hardening beyond the simple control-session profile enter the roadmap?
- TBD: when should keyboard focus and activation for chrome extension fragments (`EX-33`) be added post-v1?
- TBD: what exact `1.4.0` capability resource syntax declares `effects-host` methods (`write_clipboard`, `notify`, `open`), `app-state` `fs` scopes, and `ports` loopback forwards?
