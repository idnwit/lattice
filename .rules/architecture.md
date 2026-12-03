# Architecture rules

Crate layering, forbidden edges, and size budgets. The conceptual layers (L1–L4) live in `docs/architecture/README.md`. `brickie.toml` and the nested `crates/*/brickie.toml` own the crate graph (bricks, rules, links, exports). This file keeps the principles behind it.

Adapted from luvox `BRICKIE.md` and `AGENTS.md`.

## Rules

1. Dependencies point down only, at every zoom level. No cycles. Siblings in one row never depend on each other.
2. Trust boundaries are missing edges. If a crate must not see something, it has no path to it.
3. Concrete I/O (quinn, UDP sockets, wasmtime, NSH) lives in adapter and UI crates and in binaries (wiring and I/O loops only). Hosts may use `tokio`. Contract and base crates do not depend on `tokio`, `quinn`, or sockets. Kinds: see Map.
4. Binaries are thin composition roots: wiring and lifecycle only.
5. Add a trait only at a real I/O or protocol boundary. No god-traits, no pass-through wrappers.
6. Name adapters after what they wrap: `lattice-quic`, not `lattice-transport-impl`.
7. Features are additive. `--all-features` must build. `cfg(target_os)` only in adapters and binaries.
8. A shared crate needs more than one real user. Never a dumping ground.
9. Create crates lazily: a crate appears when its first code lands. The first split from the single `lattice` crate is one `refactor(build)` PR.

## Map

The graph is a zoomable map ([BRICKIE.md](../BRICKIE.md)). L0 holds 9 boxes and is full: five binary leaves in `bins/<name>/` (the BRICKIE.md rule 1 exception) and four library composites whose crates live in `crates/<composite>/`. `brickie design show` prints the levels, exports, rules and links; this tree only names each crate's kind, which rules 3 and 4 and `engineering.md` use. Package names are in brackets where they differ from the folder.

```
bins/       binaries: L0 leaves
  latticed                             bin       worker daemon
  latticed-proc                        bin       process daemon (frozen, upgrades in place: D60)
  deck [lattice-deck]                  bin       macOS + iOS app on NSH
  cli [lattice]                        bin       CLI: add-deck, config
  relay [lattice-relay]                bin       public UDP relay
crates/
  hosts/    lib: node hosts and their local protocols
    worker [lattice-worker]            host      proc client, apps runner, state streams
    control [lattice-control]          contract  control socket codec, worker config model
    proc/                              the frozen process daemon's libraries
      wire [lattice-proc-wire]         base      frames, TLV fields
      ipc [lattice-proc-ipc]           base      v1 messages, ids, socket path, v1 fixtures
      state [lattice-proc-state]       adapter   latticed-proc journals and process table in shared-memory regions (D60)
    deck-core [lattice-deck-core]      host      worker links, instance replicas
    deck-ui [lattice-deck-ui]          ui        NSH components, layouts, tokens
  net/      lib, platform
    transport [lattice-transport]      contract  Transport/Conn traits, PathInfo, LinkStatus
    relay-proto [lattice-relay-proto]  contract  relay codec, token table, relay engine
    sync-proto [lattice-sync-proto]    contract  sync wire messages, framing
    link [lattice-link]                adapter   LinkCore: registrations, sessions, link peers, dial flow, pings, socket shell, relay types, LinkHandle, path list, select, candidates, punching, LAN list (D64 steps 1–7)
    link-session [lattice-link-session] contract Noise_IK on snow, mac1, mac2, cookies, handshake budget, sessions (D64 step 3)
    quic [lattice-quic]                adapter   one owner task per node over quinn-proto (D56), on lattice-link
  apps/     lib, platform
    app [lattice-app]                  contract  App trait, Ctx, instance records
    app-macros [lattice-app-macros]    base      #[interface]
    app-guest [lattice-app-guest]      contract  ABI v0 guest glue
    package [lattice-package]          contract  packages, manifests, hashes (D44)
    wasm [lattice-wasm]                adapter   wasmtime host, ABI v0
    builtin-apps [lattice-builtin-apps] contract built-in packages, embedded (D44)
    echo, terminal [lattice-app-*]     app       built-in apps, built to WASM (D42–D44)
  common/   lib, base: shared by every library
    key [lattice-key]                  base      NodeId, node key
    state [lattice-state]              base      synced types
    state-macros [lattice-state-macros] base     #[derive(Synced)]
    files [lattice-files]              base      dir lock, atomic writes (sync std + flock)
```

Every brick, leaf or composite, has a `README.md` that is the single source of its root module docs (BRICKIE.md rule 18). Binary leaves link to exact children today (`latticed-proc -> hosts/proc`, `relay -> net/relay-proto`; `deck` has no link to `hosts/worker`). An L0 rule cannot name a child, though: `latticed-proc -> hosts`, `relay -> net` and `tag:bin -> tag:lib` would also allow a new link to any other exported child. What keeps the narrow edges is `scripts/check-proc-deps.sh` (latticed-proc, proc-wire, proc-ipc and proc-state, dev-deps included) and the `deny.toml` wrappers (production edges: `lattice-link`, `lattice-link-session`, `lattice-quic`, `lattice-transport`, `lattice-sync-proto` keep the relay off; `lattice-worker`, `lattice-proc-ipc`, `lattice-proc-state` keep the deck and cli off; `lattice-proc-wire` keeps everyone but `lattice-proc-ipc` off). Each rule's reason names its check. Inside `hosts`, the only rule is `worker -> proc`: only the worker host speaks proc IPC v1. `hosts/proc` is a nested composite (`wire`, `ipc`, `state`) with one rule, `ipc -> wire`; it exports all three, because `lattice-proc-ipc` re-exports the frame types and brickie checks an edge against the crate that defines the item. The roads between boxes live only in the design, never here (BRICKIE.md rule 17). Planned crates (`lattice-sync`, `lattice-layout`, `lattice-identity`, `lattice-app-wit`, `lattice-vt`) join a composite when their code lands; L0 is full, so a new binary means regrouping first. Status per crate: [docs/architecture/09-platform-l1.md](../docs/architecture/09-platform-l1.md).

### Source-side checks

Two tools split the job:

- brickie checks the roads between L0 boxes and inside each composite. It checks an edge at the lowest common ancestor. A binary leaf's links name exact children, so its edges are exact. A road out of a composite (`hosts -> net`) opens to every child of that composite.
- `deny.toml` (`cargo deny check bans`, production edges only) checks which crate may use which: each guarded crate lists its allowed direct dependents in `wrappers`, which also forbids every other crate from using it. It closes the gap a composite's road leaves open (for example `lattice-control` reaching `lattice-quic`).
- `scripts/check-proc-deps.sh` (CI job `proc-deps`, in `ci-ok`) checks the frozen daemon: `latticed-proc`'s non-dev dependencies are a subset of `lattice-proc-ipc`, `lattice-proc-state` and `rustix`, `lattice-proc-wire` has none, `lattice-proc-ipc` only `lattice-proc-wire`, and `lattice-proc-state` only `rustix`.

Guarded crates and why:

| Crate | Keeps |
|---|---|
| `lattice-proc-ipc` | Only the worker host speaks proc IPC v1 (trust boundary) |
| `lattice-proc-wire` | Only the v1 codec builds on the framing; others reach the frame types through `lattice-proc-ipc` |
| `lattice-proc-state` | Only the frozen daemon keeps its state in regions (D60): shared memory and its `unsafe` stay there |
| `lattice-quic`, `lattice-wasm`, `quinn-proto`, `wasmtime` | Hosts, contracts and the UI never reach adapters; only binaries pick them (rule 3) |
| `lattice-relay-proto` | Only the link (with its session crypto) and the relay speak the relay wire; the QUIC node does not since D64 step 6 |
| `lattice-link` (D64) | `lattice-quic` runs over it; `latticed` and the deck hold its `LinkHandle` (step 5). Hosts, contracts and the UI never reach it |
| `lattice-link-session` (D64) | Only `lattice-link` runs the session crypto; it alone uses `snow` and `chacha20poly1305`, and with `lattice-key` `blake2` |
| `lattice-files` | The dir lock and atomic writes reach only the binaries and the two node hosts (`lattice-worker`, `lattice-deck-core`); `lattice-control` stays sans-IO, the UI library never touches disk |
| `tokio` | No runtime in contract and base crates (rule 3) |
| `nsh-core` | One UI library (D39) |
| `lattice-worker`, `lattice-deck-core`, `lattice-deck-ui`, `lattice-control` | Each is run only by its binary |
| `lattice-builtin-apps` | Built-in packages ship in the deck only (D44) |
| `lattice-transport`, `lattice-sync-proto`, `lattice-package` | The UI library and `lattice-control` reach no more wire than they need |

Test-only edges are not in the cargo-deny graph; brickie checks them as `--scope test` links.

TBD: the brickie feature that would make `deny.toml` unnecessary for crate edges: a child-qualified `from` at the lowest common ancestor (`hosts/deck-core -> net/transport`), or an `imports` list on a composite.

## Forbidden edges

| From | Must not reach | Why |
|---|---|---|
| `latticed-proc` | anything but `lattice-proc-ipc`, `lattice-proc-state`, `rustix`, std | Frozen daemon. Never restarts for upgrades; replaces its own image (D60) |
| `lattice-proc-ipc` | anything but `lattice-proc-wire`, std | Linked into the frozen daemon |
| `lattice-proc-wire` | anything but std | Linked into the frozen daemon |
| `lattice-proc-state` | anything but `rustix`, std | The region layout outlives an image; nothing else may shape it |
| any library except `lattice-deck-ui` | NSH crates | One UI library (D39). App crates never reach NSH: viewers are WASM and draw through the deck's view-tree interpreter (D42) |
| `lattice-sync` | `lattice-quic`, `quinn` | Sync is transport-agnostic |
| `lattice-relay` | `lattice-sync`, `lattice-identity` | Relay sees only ciphertext |
| `lattice-app-wit` | wasmtime | Contract, not host |

## Ownership: no locks

Sans-IO cores need one driver. Shared mutable memory is forbidden in our code.

1. Every piece of mutable state has exactly one owner: one task or thread that reaches it through `&mut`. Others reach it only by message: a bounded channel to the owner, a `oneshot` for the reply.
2. A sans-IO core takes `&mut self`, returns actions, and has one caller: its owner task.
3. Forbidden in `crates/` and `bins/`: `std::sync::{Mutex, RwLock, Condvar, Barrier, Once, OnceLock, LazyLock}`, every `std::sync::atomic` type, `tokio::sync::{Mutex, RwLock, Semaphore, Notify, OnceCell, SetOnce, Barrier}`, `std::cell::{Cell, RefCell, OnceCell, LazyCell, UnsafeCell}`, `futures::lock::Mutex`, `parking_lot`, `arc-swap`, `dashmap`, `once_cell`. `OnceLock` and `LazyLock` stay forbidden even for immutable statics. Unbounded channels are forbidden too: `tokio::sync::mpsc::{unbounded_channel, UnboundedSender, WeakUnboundedSender, UnboundedReceiver}`, `futures_channel::mpsc::{unbounded, UnboundedSender, UnboundedReceiver}`, `std::sync::mpsc::{channel, Sender}`.
4. Allowed: `tokio::sync::{mpsc (bounded), oneshot, watch, broadcast}`; `std::sync::mpsc::sync_channel` (`SyncSender`) between sync threads; `futures-channel::oneshot` in crates without tokio (contract and base crates). `watch` only publishes what its owner computed, with one exception: a handle-to-owner signal (a latch or counter) that handles write only through `send_if_modified` or `send_modify` and that only the owner loop reads (`docs/architecture/12-node.md` rules 18–19); a `watch::Ref` never outlives one expression. `Arc<T>` only for immutable `T`.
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

Temporary: none. M2.15 is complete: every temporary row is gone (ROADMAP order: network first; the network rows ended with M2.14(c)).

Steps: M2.15 step 1 small removals (done: no rows left); step 2 calls (done: no rows left); step 3 deck pairing (done: no rows left); step 4 worker files owner (done: no rows left); step 5 bounded deck channels (done: no rows left).

## Budgets

| Budget | Limit | Enforced by |
|---|---|---|
| `latticed-proc` | ≤ 1,500 lines, tests excluded | `scripts/check-budgets.sh` (CI job `budgets`, in `ci-ok`) |
| `lattice-proc-wire` | ≤ 500 lines, tests excluded | Same check |
| `lattice-proc-ipc` | ≤ 1,500 lines, tests excluded | Same check |
| `lattice-proc-state` | ≤ 1,500 lines, tests excluded | Same check (D60) |
| Function | ≤ 60 lines | clippy `too_many_lines` (deny) |
| File | ≤ 400 lines | Unenforced (review): brickie has no file-size metric |
| `lattice-link` (D64) | ≤ 6,000 lines, tests excluded, from D64 step 3 through M2.5 (owner sign-off; 15-link.md, open question 11); 1,350 at step 1, 4,000 at step 2. Re-measured after M2.5 | Same check |
| `lattice-link-session` (D64) | ≤ 1,350 lines, tests excluded (1,149 at the split, D64 step 3) | Same check |
| Cognitive complexity | ≤ 15 | brickie `[[complexity]]` in `brickie.toml`, prod scope (error) |

Lines, tests excluded: the physical lines of every `*.rs` file under the crate's `src/` (and `build.rs`), blank lines, comments and docs included, minus each `#[cfg(test)]` module: an inline `mod name { … }` from its attributes through its closing brace, and a file module `mod name;` with its files (`name.rs`, `name/`). Only contiguous single-line attributes right above the `mod` are recognised; a test module the script cannot close fails the check. `tests/`, `benches/` and `examples/` never count. The limits live in `scripts/check-budgets.sh`; keep this table in sync. Each limit was set at the crate's size plus about 15%, rounded to 50. A crate that outgrows its budget splits, the way `lattice-proc-wire` left `lattice-proc-ipc`; raising a limit needs the owner's sign-off.

## `latticed-proc` is a sealed shell

- Pure I/O, sync, single-threaded. Budgeted by size and edges, not by purity: each of its crates has its own line budget (Budgets above).
- Its journals and process table sit in regions of `lattice-proc-state`, whose `core` is sans-IO (`verification.md`); its fan-out state stays inside it. On `Upgrade` it `execve`s the new binary (D60, [14-proc-state](../docs/architecture/14-proc-state.md)).
- It is one of three crates with `unsafe`; the others are `lattice-proc-state` and `lattice-app-guest` (`engineering.md` › Lints).
- Its nested `AGENTS.md`, created with the crate, repeats these rules. So will `lattice-proc-ipc`'s (planned): v1 frozen, optional tags only, fixtures never regenerated.

## Brickie

Design philosophy (zoom levels, OOP, KISS, DRY): [BRICKIE.md](../BRICKIE.md). Run `brickie llms.txt` for exact syntax. L0 tags: `bin` (latticed, deck, cli), `lib` (hosts, net, apps, common), `platform` (net, apps), `base` (common). `relay` and the frozen `latticed-proc` have no tag: each has its own rules (`relay -> net`, `relay -> common`, `latticed-proc -> hosts`). Inside a composite, rules name the crates or local tags (the `runtime` and `format` rows in apps).

- Never hand-edit any `brickie.toml` (root or nested). Change them only through `brickie design`.
- Run `brickie design show` before every design edit. Never reuse a remembered base.
- A topology change needs a design draft and user approval before code.
- Every `[[link]]` carries a `--reason`.
- Implement bottom-up: contracts, core, adapters, binaries.
- Run `brickie interface <brick>` before using a brick from outside.
- After each change: `brickie measure && brickie check --brick <path>`.
- Gate: `brickie check --measure --format short` exits 0. A stale cache is a failure. Added to `ci-ok` with a pinned version.

TBD: brickie install source and version to pin in CI.
