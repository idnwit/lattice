# hosts

Node hosts: run a worker's app instances or a deck's worker links and UI, and speak the worker's local control and process protocols.

A library composite at L0 ([BRICKIE.md](../../BRICKIE.md)). The binaries in [`bins/`](../../bins) wire these hosts to the concrete adapters (`lattice-quic`, `lattice-wasm`) and run them. The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in hosts` prints it.

## Responsibilities

- The worker host: deck connections, the apps runner, journals and state streams, and the client side of proc IPC v1.
- The worker's local contracts: the control socket codec and the `config.toml` model.
- The process daemon's libraries: the frozen proc IPC v1 and the regions that keep its journals across its in-place upgrade.
- The deck host and the deck UI library.

Not responsible for:

- Concrete I/O adapters: QUIC, UDP sockets, wasmtime. Binaries pick them (`.rules/architecture.md` rule 3).
- Process lifecycle and `main`: each host is run only by its binary (`deny.toml` wrappers).
- Wire formats between nodes: those live in [`net`](../net/README.md).

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `worker` | [`lattice-worker`](worker/README.md) | Worker host: proc daemon client, journals, apps runner, state streams, serves deck connections |
| `control` | [`lattice-control`](control/README.md) | Control socket codec (specs/core/00-system-model.md) and `config.toml` model (specs/features/settings.md). Sans-IO |
| `proc` | composite: [`proc`](proc/README.md) | The frozen process daemon's libraries: proc IPC v1 (`lattice-proc-wire`, `lattice-proc-ipc`) and the regions that hold its journals (`lattice-proc-state`, D60) |
| `deck-core` | [`lattice-deck-core`](deck-core/README.md) | Deck host: worker links, pairing, instance replicas. No UI |
| `deck-ui` | [`lattice-deck-ui`](deck-ui/README.md) | NSH UI library: tokens, components, workspace, layouts (D39, D42) |

All five are exported. The only inner rule is `worker -> proc`: only the worker host speaks proc IPC v1 (trust boundary, [04-worker](../../docs/architecture/04-worker.md)). The road opens all of `proc`; `deny.toml` keeps the worker host on `lattice-proc-ipc`, off `lattice-proc-wire` and `lattice-proc-state` (only the frozen daemon uses the regions). The deck side has no road to `worker` or `proc`.

The root `Cargo.toml` lists the crates of `hosts` by name, because the `proc` folder is not a crate: a new child crate must be added to its `members` too.

## Design

- Out of the composite, `hosts` reaches the platform (`net`, `apps`) and `common`. `deny.toml` narrows that road per crate: for example `lattice-control` never reaches `lattice-transport`, and only the two node hosts and the binaries `lattice`, `latticed` and `lattice-deck` use `lattice-files`.
- Shared mutable state is forbidden: each host's state has one owner task ([.rules/architecture.md](../../.rules/architecture.md) › Ownership: no locks).
- Owner docs: [04-worker](../../docs/architecture/04-worker.md), [05-deck](../../docs/architecture/05-deck.md), [02-sync](../../docs/architecture/02-sync.md).
