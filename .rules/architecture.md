# Architecture rules

Crate layering, forbidden edges, ownership, and size budgets. `brickie.toml` and nested `crates/*/brickie.toml` own the concrete crate graph. This file owns the principles behind that graph.

The archived pre-greenfield design documents under `docs/architecture/` are historical reference only. Their crate names, budgets, scripts, and architecture documents do not describe the active greenfield workspace unless explicitly ported here.

## Prime directive

**Simple contracts, bounded complexity.** Always build by encapsulating each hard problem inside one bounded domain behind the smallest honest contract. Complexity may move inward or downward into an implementation box, never outward or upward into callers, shared contracts, or neighbouring boxes. This principle overrides convenience abstractions and shared “god” interfaces.

## Capability tree

1. Domain roots expose **what** the system can do, not **how** it is implemented.
2. Capability contracts and shared domain protocols live at the visible root of their domain.
3. Implementations live below `impls/`, grouped first by the capability they implement and then by mechanism.
4. Leaf names name concrete mechanisms: `udp`, `loopback`, `quic`, `hybrid`.
5. The folder tree is the architecture tree. Brickie mirrors it as closely as possible.
6. Composition roots choose implementation leaves. Contracts do not change when production and tests choose different leaves.

Network-domain shape:

```text
crates/net/
├─ identity/                    node identity keys and validation
├─ link/                        peer-link contract
├─ reliable/                    reliable transport contract
├─ relay/                       shared sans-IO relay wire, client and server engines
├─ rpc/                         shared RPC framing, channels, and method dispatch
└─ impls/
   ├─ relay/udp/               UDP relay implementation
   ├─ link/
   │  ├─ crypto/               Noise control-session boundary
   │  ├─ hybrid-engine/        sans-IO hybrid peer-link engine
   │  ├─ hybrid/               generic PeerLink implementation wiring
   │  ├─ udp/                  UDP datagram adapter
   │  └─ loopback/             deterministic in-memory datagram adapter
   └─ reliable/
      └─ quic/                 QUIC reliable transport implementation
```


## Leaf crate shape

Leaf crates follow [BRICKIE.md](../BRICKIE.md) › Leaf crate shape. In short: crate roots are indexes, modules are private by default, one file carries one responsibility, the README owns the design and entry-point usage, and the file tree must reveal the crate's major parts. README usage sections must show the real public API concisely. Contract READMEs additionally include minimal compiling mock implementations of their central traits so the interface shape is visible to implementors.

## Dependencies

1. Dependencies point from mechanism toward contract, shared protocol, or independent library:

   ```text
   impl ──▶ contract/protocol/lib
   contract ─╴not──▶ impl
   lib ─╴not──▶ Lattice domain
   ```

2. No cycles at any zoom level.
3. Trust boundaries are missing edges. If a crate must not see something, it has no dependency path to it.
4. `lib` in the diagram means a named, single-purpose reusable library, never a generic `crates/libs/` collection. It must not know Lattice identities, contracts, relay semantics, QUIC, or product policy.
5. Contract crates contain semantics, types, traits, and errors only. They do not depend on implementations, sockets, runtimes, or concrete cryptography.
6. A shared sans-IO protocol may live at the domain root when it is a domain primitive used by multiple sides, such as `net/relay`.
7. Add a trait only at a real I/O, ownership, or protocol boundary. No god-traits and no pass-through wrappers.
8. A shared crate needs more than one real user. Never create dumping-ground crates named `common`, `core`, or `utils` inside a domain.
9. Create crates lazily: a crate appears when its first real code lands.

## I/O and composition

1. Concrete I/O lives in implementation leaves and binaries: UDP sockets, QUIC libraries, filesystems, OS network events, UI frameworks.
2. Sans-IO engines own no socket, task, thread, clock source, or runtime.
3. Adapters are thin: translate I/O events, time, and OS signals into engine inputs; perform engine outputs.
4. Binaries are thin composition roots: wiring and lifecycle only.
5. Features are additive. `--all-features` must build. `cfg(target_os)` belongs only in adapters and binaries.
6. Name implementations after their mechanism: `reliable-quic` or `link-udp`, not `reliable-impl`.

## Ownership: no locks

Sans-IO cores need one driver. Shared mutable memory is forbidden in our code.

1. Every piece of mutable state has exactly one owner: one task or thread that reaches it through `&mut`. Others reach it only by message: a bounded channel to the owner, a `oneshot` for the reply.
2. A sans-IO core takes `&mut self`, returns actions, and has one caller: its owner task or owner object.
3. Forbidden in active `crates/`: `std::sync::{Mutex, RwLock, Condvar, Barrier, Once, OnceLock, LazyLock}`, every `std::sync::atomic` type, `tokio::sync::{Mutex, RwLock, Semaphore, Notify, OnceCell, SetOnce, Barrier}`, `std::cell::{Cell, RefCell, OnceCell, LazyCell, UnsafeCell}`, `futures::lock::Mutex`, `parking_lot`, `arc-swap`, `dashmap`, `once_cell`. `OnceLock` and `LazyLock` stay forbidden even for immutable statics. Unbounded channels are forbidden too.
4. Allowed: `tokio::sync::{mpsc (bounded), oneshot, watch, broadcast}`; `std::sync::mpsc::sync_channel` (`SyncSender`) between sync threads; `futures-channel::oneshot` in crates without tokio. `Arc<T>` only for immutable `T`.
5. Scope: our code. Dependencies may lock internally. When a dependency API demands `Send + Sync` state behind `&self` callbacks, the shared part holds only a channel end.
6. Inter-process exclusion such as file locks is not shared memory and is allowed.
7. Exceptions need one `#[expect(clippy::disallowed_types, reason = "…")]` or `disallowed_methods` per item and explicit owner sign-off. Never module- or crate-wide, except test fakes.

Enforced by clippy `disallowed_types`, `disallowed_methods`, and `await_holding_invalid_type` in `clippy.toml`.

## Budgets

| Budget | Limit | Enforced by |
|---|---|---|
| Function | ≤ 60 lines | clippy `too_many_lines` |
| File | ≤ 400 production lines, tests excluded | review; automated check TBD |
| Cognitive complexity | ≤ 15 | brickie `[[complexity]]` |

A crate that outgrows its responsibility should split by capability/mechanism rather than raise budgets silently. Crate-specific line budgets from the archived pre-greenfield workspace are not active greenfield gates.

## Brickie

Design philosophy: [BRICKIE.md](../BRICKIE.md). Run `brickie llms.txt` for exact syntax.

- Never hand-edit an established `brickie.toml`. Change it only through `brickie design`.
- Exception: the initial greenfield bootstrap graph may be created manually once because the previous graph was removed with the pre-greenfield workspace. After that bootstrap, use `brickie design`.
- Run `brickie design show` before every design edit. Never reuse a remembered base.
- A topology change needs a design draft and user approval before code.
- Every `[[link]]` carries a reason.
- Implement bottom-up: contracts, shared sans-IO protocols, engines, adapters, binaries.
- Run `brickie interface <brick>` before using a brick from outside.
- Gate: `brickie check --measure --format short` exits 0. A stale cache is a failure.

TBD: brickie install source and version to pin in CI.
