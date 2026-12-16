# Verification

How we prove protocol and state code correct. Applies to the components in the scope table. Elsewhere, `engineering.md` testing rules are enough.

Adapted from luvox `VERIFICATION.md` and `formal-verification.md`, scaled down.

## Test layers

1. **Component-first, Rust-first.** Each crate proves its own contract with Rust tests (unit, proptest, component integration). Compile-time types and contracts make the composition align; a green component suite is the default evidence for review.
2. **No bash test automation.** Automated assertions, lifecycle checks, pairing/config mutation, log parsing, retries, and fault scenarios are Rust tests. Shell scripts are thin manual lab helpers only and never own pass/fail logic; `dev.sh pair` is a temporary lab setup helper until `lattice config set` lands (see `17-dev-compose.md`).
3. **Simulated network by default.** Multi-node, relay, partition, latency, drop, reconnect, RPC, and sync scenarios run in-process over loopback/memory adapters (`lattice-link-loopback`, `lattice-reliable-memory`, `MemoryConn`, in-process `NodeRuntime`, `TestAppContext`). Inject faults in the simulator, not in containers.
4. **Real binaries in Rust tests when OS behavior matters.** Process, PTY, signals, socket, daemon (`lattice-proc-daemon`), and binary lifecycle tests spawn real binaries or run the real daemon in-process from Rust integration tests with bounded waits and temp dirs; no containers required.
5. **Docker Compose is the optional final manual UI check.** When Docker is available, compose runs a small, fixed UI lab for an agent to see the actual GPUI deck, interact (screenshot/click/type/clipboard), and capture evidence under `.generated/lab/<scenario>/`. It is not a scripted CI test, not a fault-injection harness, and not required to pass automated tests. Small scenarios only (first-run/add-worker, demo/sample picker, terminal pane, one restart/reconnect view).
6. **Small focused e2e cases.** Split scenarios per component/behavior and name them by the rule they prove. One broad script that greps many logs is not acceptable evidence.

## Rules

1. **Sans-IO core.** Protocol and state logic are sync structs driven by events. Thin tokio or `poll` wrappers do the I/O.
2. **Deterministic core.** No `Instant::now`, `SystemTime::now`, `thread_rng`, or `HashMap` iteration in a core. Inject the clock and a seeded RNG. Use `BTreeMap`.
3. **Invariants first.** Write the invariant in the owning spec's `## Invariants` section (`spec-first.md`) before code.
4. **RED before GREEN.** The test or proof must fail on a placeholder first. Show the RED output in the PR description, or land the test as `#[ignore]` and un-ignore it in the implementation commit. Never land a red commit: every commit reaches `main` (rebase merge).
5. **Never weaken a check to pass.** No loosened assert, widened bound, new `assume`, or deleted case without owner sign-off in the PR.
6. **Independent oracles.** Roundtrip, conservation, or recompute-from-scratch. Never restate the formula under test.
7. **Named assumptions.** Every `kani::assume` names who enforces it. An `UNREACHABLE` assertion is a failed proof. `#[cfg(kani)]` may only shrink bounds.
8. **Stub what we do not own.** Never model-check crypto, quinn, tokio, wasmtime, or Loro internals. Test our code around them.
9. **Single owner.** A core is called only by its owner task (`architecture.md` › Ownership: no locks). Tests drive it the same way: events in, actions out.

## Scope

Rows that cite `architecture/01`–`16` describe the archived pre-greenfield implementation and are kept as historical verification records. New greenfield verification rows must cite `docs/specs/`, the normative contracts.

| Component | Invariants | Technique | When |
|---|---|---|---|
| Relay codec and demux ([01](../docs/architecture/01-transport.md)) | No panic on any bytes. `0x00–0x2F` relay, `0x30–0x3F` peer control, rest QUIC: the split is right. Roundtrip | fuzz, proptest roundtrip | first codec |
| Relay token table (01) | `SEND` accepted only from the token's bound address. Expiry honored | Kani inductive step | planned, once `stable` |
| `latticed-proc` IPC TLV ([04](../docs/architecture/04-worker.md)) | No panic on frames. Unknown tag ignored. Unknown type gives `Error{unsupported}` | fuzz, golden v1 fixtures | first codec |
| Journal and fan-out (04; regions: [14](../docs/architecture/14-proc-state.md)) | `start_off ≤ end_off`. Offsets only grow across `Trim`. Region size ≤ budget. Kept bytes ≤ budget. Oldest dropped first. `Gap` exactly when dropped. Same entries as the pre-D60 heap journal run with the region's data capacity. A region resumes to the same state. Slow subscriber never blocks | proptest state machine against the heap journal model, resume proptest, upgrade integration test | done (D60) |
| Sync log validation ([02](../docs/architecture/02-sync.md)) | `seq` contiguous, `prev_hash` chain holds, signature checked | fuzz decoder, proptest | first code |
| Snapshot and compaction (02) | `fold(snapshot + tail) == fold(all)`. Resume loses and duplicates nothing | proptest oracle; Stateright 2–3 nodes | Stateright planned |
| `Doc` / Loro (02) | Any order or duplication of writer logs converges | proptest permutations | first code |
| Relay client pin FSM (01, Relay rules 24–28; [specs/core/01-connectivity.md](../docs/specs/core/01-connectivity.md) › Invariants) | Id adopted only from a nonce-matched `COOKIE`. One mismatch never stops registration. All-zero cookie without an expected id. A pin for another host is ignored; an explicit id is never overwritten. Config writes serialized | proptest, unit tests | pin and write rules: unit tests (M2.11). FSM: unit tests and proptest (M2.8) |
| Worker control socket codec ([specs/core/06-system-model.md](../docs/specs/core/06-system-model.md)) | No panic on frames. Unknown type gives `Failed{control.unsupported}`. Frame > 64 KiB closes | fuzz `control_decode`, proptest | proptest (M2.11). Fuzz: planned |
| Pairing peer payload and pinned-peer config ([specs/core/07-pairing.md](../docs/specs/core/07-pairing.md)) | Payload parsing never panics. Text over `MAX_PAIR_PAYLOAD_BYTES` is refused. Own-payload rendering roundtrips through validation. Unknown fields are ignored. Non-canonical peer ids, mismatched embedded ids, self-pairing, invalid names, and duplicate pinned peers are rejected | parser fuzz or mutation corpus, payload roundtrip proptest, config roundtrip tests | boundary and config unit tests done; fuzz and proptest planned |
| Peer ping, path selector and direct paths ([13](../docs/architecture/13-path-control.md)) | A path dies within 3 s of its failure; one lost ping never stalls. RTT known while the path is alive; a stalled peer has none. A dead current path fails over in the same step; no upgrade without 2 better rounds; `select` is pure; no switch calls `path_changed`. A forged, replayed or stale `CANDIDATES`, or one outside the session, never enters the path list. `CANDIDATES` decode never panics and roundtrips. A punch round stays in its volume; losing the direct path falls back to the relay on the same connection | event-sequence unit tests, proptest over RTT and loss series, codec proptest and fuzz, two-`Node` harness | pings done (M2.16); `CANDIDATES` record codec, selector and punching done (M2.5, D64 step 7) |
| Registrations and pings (`LinkCore` since D64 step 6), `Node` and deck `Link` ([10](../docs/architecture/10-netcore.md), [12](../docs/architecture/12-node.md), [15](../docs/architecture/15-link.md)) | A send error never ends a connection. A network change or wake re-registers every live registration at once. A suspect registration retries after `REGISTER_FAST`, doubling per unanswered retry up to `REGISTER_RETRY`, until a `REG_OK` for one of its last 2 `REGISTER`s. `healthy` exactly from peer pings: false when no path is alive, true at the next `PEER_PONG`; QUIC traffic, ACK-only included, never changes it. A dead relay path re-registers at once; an accepted `REG_OK` pings its peers. A connection's status turns unhealthy on a stall and healthy on recovery; its end is published once and kept. A silent peer's connection lives until `SURVIVE_OUTAGE`. Same events, same actions. A cancelled `read` loses no bytes. Scenarios S1–S8 and S10–S13 hold | event-sequence unit tests, proptest, two-`LinkCore` and two-`Node` harness | `lattice-link` `tests_scenarios`: S1, S2, S3, S5, S6, S7, S10, S12, `a_wall_clock_jump_on_any_event_is_a_wake`, proptest `the_same_events_give_the_same_actions` (one relay-homed pair on `harness::Pipe`; S5 and S12 end at the link session, not at QUIC). `tests_ping`: health, pokes, dead relay paths. `lattice-relay-proto` `client/tests/retry.rs`: the retry waits and the last 2 `REGISTER`s. `lattice-quic` two-`Node` harness: S4, S8, S11, S13, send errors, ACK-only sends, stall status, the end, `SURVIVE_OUTAGE`; `api/tests.rs`: cancelled reads. `lattice-quic` `tests_direct`: S9 (relay, punched direct and back on one connection). Uncovered: S5, S6 and S12 through QUIC on `LinkCore`; S2 on a NAT64 network (11-recovery-scenarios.md, TBD) |
| Link handshake, sessions and peers ([16](../docs/architecture/16-link-handshake.md), D64) | 16-link-handshake.md › Invariants 1–19: no peer before key confirmation; no Diffie-Hellman for a spoofed flood; trusted pairs handshake under a flood; replays open nothing without a clock; aliased NodeIds refused; no reply bigger than its request; fair eviction, held peers kept; `PeerAddr`s recycle only when unnamed; `UNKNOWN_INDEX` never removes; retransmits end; handshakes poke; restarts reset within `TICK` plus 3 RTTs; no QUIC and no `REGISTER` before their proof; punching only for connected peers; an outage across a rekey keeps the session; an `INIT`'s static key is its NodeId's; crossing handshakes converge; a hard key age. Noise itself: `snow`'s test vectors (rule 8: never model-check crypto) | proptest, handshake sequences, decode fuzz, two-`LinkCore` and two-`Node` harness | frame and record codecs, X25519 and `tag` known-answer tests done (D64 step 2); invariants 1–11, 14 (link part), 17–19 done on branch `feat/link-step3`; through QUIC since D64 step 6; invariant 15 and invariant 13 on punched paths: D64 step 7 |
| Instance reconciler ([specs/app_sdk/00-instance-modes.md](../docs/specs/app_sdk/00-instance-modes.md) IM-12 to IM-27, [11-instance-directory.md](../docs/specs/app_sdk/11-instance-directory.md) ID-35 to ID-37) | One instance per scope. Reconcile then apply converges in one step. A `failed` instance on its selected package is never restarted. Package replace keeps the `iid` under a new incarnation and retires the old one | table tests, proptest with a fixed seed, `AppHost` integration tests | done (R5 WP6a) |
| No shared state (`architecture.md` › Ownership: no locks) | No lock, atomic, shared cell or unbounded channel outside the Lock exceptions table | clippy `disallowed_types`, `disallowed_methods`, `await_holding_invalid_type` (deny, `clippy.toml`) | always |

## Review test map

| Change area | Default Rust evidence |
|---|---|
| Transport, relay, link, pairing | `cargo gc test -p lattice-link-hybrid -p lattice-hybrid-engine -p lattice-relay-proto -p lattice-relay -p lattice-node -p lattice-pairing --locked`; simulator harnesses in `crates/net/impls/link/*/tests` and `crates/hosts/node/tests` |
| Sync, replica, RPC, workspace | `cargo gc test -p lattice-sync-state -p lattice-sync-replica -p lattice-workspace-owner --locked`; `cargo gc test -p lattice-deck-session --test session --locked` |
| Process daemon, terminal app | `cargo gc test -p lattice-proc-client -p lattice-proc-state -p lattice-proc-ipc -p latticed-proc -p latticed --locked`; `cargo gc test -p lattice-app-runtime --test process_wiring --test e2e --locked`; `cargo gc test -p lattice-app-host --locked` (`tests/transactions.rs`) |
| Terminal grid/emulator/input | `cargo gc test -p lattice-terminal-grid -p lattice-terminal-emulator -p lattice-terminal-common -p lattice-input-events --locked` |
| Deck viewer/UI/input | `cargo gc test -p lattice-deck-gpui -p lattice-deck-model -p lattice-deck-bridge -p lattice-deck-session -p lattice-deck --all-features --locked`; optional Docker UI lab screenshot |
| Docs/compose lab only | no automated Docker lane; manual lab evidence in PR |

## CI

- proptest runs with a fixed `PROPTEST_RNG_SEED`. Commit regression files.
- IPC gate: a test decodes the checked-in v1 golden frames. Fixtures are never regenerated; v1 changes may only add optional tags.
- Fuzz: `fuzz/` targets run 5 min nightly, outside `ci-ok`.
- Kani: runs only when proof code changes. Becomes required once stable.
