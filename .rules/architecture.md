# Architecture rules

Crate layering, forbidden edges, and size budgets. The conceptual layers (L1–L4) live in `docs/architecture/README.md`. `brickie.toml` owns the crate graph (bricks, rules, links). This file keeps the principles behind it.

Adapted from luvox `BRICKIE.md` and `AGENTS.md`.

## Rules

1. Dependencies point down only. No cycles. Crates in the same row never depend on each other.
2. Trust boundaries are missing edges. If a crate must not see something, it has no path to it.
3. Concrete I/O (quinn, UDP sockets, wasmtime, NSH) lives in adapter crates (row 2) and binaries (row 0, wiring and I/O loops only). Hosts (row 1) may use `tokio`. Core and contract crates (rows 3–5) do not depend on `tokio`, `quinn`, or sockets.
4. Binaries are thin composition roots: wiring and lifecycle only.
5. Add a trait only at a real I/O or protocol boundary. No god-traits, no pass-through wrappers.
6. Name adapters after what they wrap: `lattice-quic`, not `lattice-transport-impl`.
7. Features are additive. `--all-features` must build. `cfg(target_os)` only in adapters and binaries.
8. A shared crate needs more than one real user. Never a dumping ground.
9. Create crates lazily: a crate appears when its first code lands. The first split from the single `lattice` crate is one `refactor(build)` PR.

## Layering

Row 0 is the top. A crate depends only on crates in lower rows.

| Row | Kind | Crates |
|---|---|---|
| 0 | bin | `latticed-proc`, `latticed`, `lattice-deck` (macOS + iOS, NSH shell: workspace, app registry), `lattice-relay`, `lattice` (CLI + `lattice-hook`) |
| 1 | host | `lattice-worker` (proc client, apps runner, state streams), `lattice-deck-core` (layout engine, instance replicas, view host) |
| 1 | app | `lattice-app-terminal` (`apps/terminal`), `lattice-app-echo` (`apps/echo`): built-in apps, built to WASM packages (D42–D44). Reach contract and base only |
| 2 | ui | `lattice-deck-ui` (NSH components, desktop and mobile layouts, tokens; `examples/` gallery) |
| 2 | adapter | `lattice-quic` (one owner task per node over `quinn-proto`: UDP socket, `NetCore`, connections; D56. Until M2.14 the code is the magic socket over the `quinn` async crate), `lattice-wasm` (wasmtime host for runner packages, ABI v0) |
| 3 | core | `lattice-sync` (streams, compaction, Loro allowed), `lattice-layout` |
| 4 | contract | `lattice-transport` (traits, path-selection FSM), `lattice-sync-proto` (sync wire messages, framing), `lattice-identity`, `lattice-app` (App trait, `Ctx`, instance records), `lattice-app-wit` (WIT, view-tree types), `lattice-relay-proto` (codec, token table, relay engine), `lattice-control` (worker control socket codec, worker config model, `worker/` lock) |
| 5 | base | `lattice-key` (`NodeId`, node key), `lattice-state` + `lattice-state-macros` (synced types, derive), `lattice-proc-ipc` (frozen: TLV codec, v1 fixtures) |

Layer 1 (platform foundation) crates exist as skeletons: rows 0–2 and 4–5 above, minus `lattice-identity`, `lattice-app-wit`, `lattice-vt`, `lattice-wasm`, `lattice-sync`, `lattice-layout`. Map: [docs/architecture/09-platform-l1.md](../docs/architecture/09-platform-l1.md).

## Forbidden edges

| From | Must not reach | Why |
|---|---|---|
| `latticed-proc` | anything but `lattice-proc-ipc`, `rustix`, std | Frozen daemon. Never restarts for upgrades |
| any library except `lattice-deck-ui` | NSH crates | One UI library (D39). App crates never reach NSH: viewers are WASM and draw through the deck's view-tree interpreter (D42) |
| `lattice-sync` | `lattice-quic`, `quinn` | Sync is transport-agnostic |
| `lattice-relay` | `lattice-sync`, `lattice-identity` | Relay sees only ciphertext |
| `lattice-app-wit` | wasmtime | Contract, not host |

## Ownership: no locks

Sans-IO cores need one driver. Shared mutable memory is forbidden in our code.

1. Every piece of mutable state has exactly one owner: one task or thread that reaches it through `&mut`. Others reach it only by message: a bounded channel to the owner, a `oneshot` for the reply.
2. A sans-IO core takes `&mut self`, returns actions, and has one caller: its owner task.
3. Forbidden in `crates/` and `apps/`: `std::sync::{Mutex, RwLock, Condvar, Barrier, Once, OnceLock, LazyLock}`, every `std::sync::atomic` type, `tokio::sync::{Mutex, RwLock, Semaphore, Notify, OnceCell, SetOnce, Barrier}`, `std::cell::{Cell, RefCell, OnceCell, LazyCell, UnsafeCell}`, `futures::lock::Mutex`, `parking_lot`, `arc-swap`, `dashmap`, `once_cell`. `OnceLock` and `LazyLock` stay forbidden even for immutable statics: the one current site (`lattice-deck` `DECK_LOCK`) goes in M2.15 step 1. Unbounded channels are forbidden too: `tokio::sync::mpsc::{unbounded_channel, UnboundedSender, WeakUnboundedSender, UnboundedReceiver}`, `futures_channel::mpsc::{unbounded, UnboundedSender, UnboundedReceiver}`, `std::sync::mpsc::{channel, Sender}`.
4. Allowed: `tokio::sync::{mpsc (bounded), oneshot, watch, broadcast}`; `std::sync::mpsc::sync_channel` (`SyncSender`) between sync threads; `futures-channel::oneshot` in crates without tokio (rows 3–5). `watch` only publishes what its owner computed, with one exception: a handle-to-owner signal (a latch or counter) that handles write only through `send_if_modified` or `send_modify` and that only the owner loop reads (`docs/architecture/12-node.md` rules 18–19); a `watch::Ref` never outlives one expression. `Arc<T>` only for immutable `T`.
5. Scope: our code. Dependencies may lock inside (tokio channels, wasmtime `Engine`, rustls, NSH). When a dependency API demands `Send + Sync` state behind `&self` callbacks, the shared part holds only a channel end.
6. Platform boundaries. tokio: tasks share nothing mutable; they talk over channels. NSH (`lattice-deck`, `lattice-deck-ui` only): UI state may live in NSH `Signal`/`Stored` on the engine thread; network and core state never do; the engine thread and tokio tasks talk only over channels. wasmtime: one owner per `Store` (the runner or viewer host); the `Engine` is shared immutably.
7. Inter-process exclusion (`DirLock`, `flock`) is not shared memory and is allowed.
8. Exception: one `#[expect(clippy::disallowed_types, reason = "…")]` (or `disallowed_methods`) per item (struct, fn, static, alias); a site may carry several. Each site has a row in Lock exceptions below with the owner's sign-off. Never module- or crate-wide, except one `expect` per `#[cfg(test)]` module or integration test file for test fakes (reason `"test fake"`).

Enforced by clippy `disallowed_types`, `disallowed_methods` and `await_holding_invalid_type` (deny; lists in `clippy.toml`, `tokio::sync::watch::Ref` for rule 4). `[workspace.lints]` and the own lint tables of `latticed-proc` and `lattice-app-guest` deny them. Unenforced: a `watch::Ref` held without an `await` in between.

### Lock exceptions

Permanent (owner sign-off):

| Site | Type | Why unavoidable |
|---|---|---|
| `lattice-app-guest` `RUNNER`, `VIEWER`, `OUT` (`src/lib.rs`) | `thread_local` `RefCell` | ABI v0 entry points have no `self`; wasm is single-threaded |
| `lattice-state` `REVISIONS` (`src/lib.rs`) | `thread_local` `Cell<u64>` | Per-thread revision counter by design |
| `lattice-deck-ui` glyph advance cache (`components/lines.rs`) | `thread_local` `RefCell` | UI-thread memo |
| `lattice-app` `Actions` (`src/view.rs`) | `RefCell` | Local to one sync `handle` call; never crosses an await or a thread |

Temporary, removed in the milestone step named in each site's `reason` (ROADMAP order: network first):

| Step | Site | Type | Removal |
|---|---|---|---|
| M2.14(c) | `lattice-quic` `MagicSocket` (`src/socket.rs`) | `Mutex`, `Notify` | `NetCore` in the `quinn-proto` owner task |
| M2.14(c) | `lattice-quic` relay-mode `Magic` maps and `lock` (`src/conn/magic.rs`, `src/conn/dial.rs`; direct mode left them in M2.14(b)) | `Mutex` | Tables of the owner task; methods become commands |
| M2.14(c) | `latticed` `Pairing` pins (`src/pair.rs`) | `Mutex` | Routing state of the owner task |
| M2.15 step 1 | `lattice-wasm` `WasmRunner` (`src/runner.rs`) | `Mutex` | `DynRunner::snapshot(&mut self)`, a cached dead flag |
| M2.15 step 1 | `latticed` `control::serve` (`src/control.rs`) | `Semaphore` | The accept loop owns a `JoinSet` and refuses at the cap |
| M2.15 step 1 | `lattice-deck` `DECK_LOCK` (`src/data.rs`) | `OnceLock` | `hold_deck_dir` returns the `DirLock`; `main` keeps it |
| M2.15 step 1 | `lattice-quic` `PinnedServer` mismatch (`src/tls.rs`, `src/conn/dial.rs`; relay mode only: the `Node` classifies the alert since M2.14(b)) | `AtomicBool` | Classify the TLS alert `crypto(0x31)` as `IdentityMismatch` |
| M2.15 step 2 | `lattice-app` ticket slot (`src/call.rs`) | `Mutex` | `futures-channel` oneshot |
| M2.15 step 2 | `lattice-deck-core` `CallQueue` (`src/calls.rs`) | `Mutex` | Bounded `mpsc` to the link owner |
| M2.15 step 3 | `lattice-deck-core` `PairingServer` invite (`src/pair.rs`) | `Mutex` | `serve_pairings` owns the invite; commands from the invite task |
| M2.15 step 4 | `latticed` `ConfigStore` (`src/config.rs`) | `Mutex` | Owned by one worker-files owner, `&mut self` |
| M2.15 step 4 | `lattice-worker` `DecksFile` writes (`src/decks_file.rs`) | `Mutex`, `AtomicU64` | Same owner; the temp counter is a field |
| M2.15 step 4 | `lattice-worker` `PeerPolicy` reread slot (`src/policy.rs`) | `Mutex` | The `follow` task owns rereads; `Reread` request with a `oneshot` |
| M2.15 step 4 | `lattice-deck-core` `TMP_SEQ` (`src/files.rs`) | `AtomicU64` | A field of the single file owner |
| M2.15 step 5 | `lattice-deck` link command queue (`src/link.rs` `start` and task fns, `CmdTx` used by `root.rs`, `pairing.rs`) | `unbounded_channel`, `UnboundedSender`, `UnboundedReceiver` | Bounded `mpsc`. TBD: what a sender does on a full queue? |

Steps: M2.14(c) `NetCore` and relay path in the owner task (D56). M2.15 step 1 small removals; step 2 calls; step 3 deck pairing; step 4 worker files owner; step 5 bounded deck channels.

## Budgets

| Budget | Limit | Enforced by |
|---|---|---|
| `latticed-proc` + `lattice-proc-ipc` | ≤ 2,500 lines | CI check, added with the crates |
| Function | ≤ 60 lines | clippy `too_many_lines` (deny) |
| File | ≤ 400 lines | `brickie --measure` (warn) |
| Cognitive complexity | ≤ 15 | `brickie --measure` (warn) |

## `latticed-proc` is a sealed shell

- Pure I/O, sync, single-threaded. Budgeted by size and edges, not by purity.
- Its journals and fan-out state sit in a sans-IO module inside it (`verification.md`).
- It is one of two crates with `unsafe`; the other is `lattice-app-guest` (`engineering.md` › Lints).
- Its nested `AGENTS.md`, created with the crate, repeats these rules. So does `lattice-proc-ipc`'s: v1 frozen, optional tags only, fixtures never regenerated.

## Brickie

Run `brickie llms.txt` for exact syntax. Rows map to tags: `bin`, `host`, `adapter`, `contract`, `base`, `frozen`; `latticed-proc` (`proc`) and `lattice-relay` (`relay`) have their own narrow rules.

- Never hand-edit `brickie.toml`. Change it only through `brickie design`.
- Run `brickie design show` before every design edit. Never reuse a remembered base.
- A topology change needs a design draft and user approval before code.
- Every `[[link]]` carries a `--reason`.
- Implement bottom-up: contracts, core, adapters, binaries.
- Run `brickie interface <brick>` before using a brick from outside.
- After each change: `brickie measure && brickie check --brick <path>`.
- Gate: `brickie check --measure --format short` exits 0. A stale cache is a failure. Added to `ci-ok` with a pinned version.

TBD: brickie install source and version to pin in CI.
