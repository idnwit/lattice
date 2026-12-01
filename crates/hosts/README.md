# hosts

Node hosts: run a worker's app instances or a deck's worker links and UI, and speak the worker's local control and process protocols.

A library composite at L0 ([BRICKIE.md](../../BRICKIE.md)). The binaries in [`bins/`](../../bins) wire these hosts to the concrete adapters (`lattice-quic`, `lattice-wasm`) and run them. The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in hosts` prints it.

## Responsibilities

- The worker host: deck connections, the apps runner, journals and state streams, and the client side of proc IPC v1.
- The worker's local contracts: the control socket codec and the `config.toml` model, and the frozen proc IPC v1 codec.
- The process daemon's state: journals and process table in regions that survive its in-place upgrade.
- The deck host and the deck UI library.

Not responsible for:

- Concrete I/O adapters: QUIC, UDP sockets, wasmtime. Binaries pick them (`.rules/architecture.md` rule 3).
- Process lifecycle and `main`: each host is run only by its binary (`deny.toml` wrappers).
- Wire formats between nodes: those live in [`net`](../net/README.md).

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `worker` | [`lattice-worker`](worker/README.md) | Worker host: proc daemon client, journals, apps runner, state streams, serves deck connections |
| `control` | [`lattice-control`](control/README.md) | Control socket codec (specs/11) and `config.toml` model (specs/10). Sans-IO |
| `proc-ipc` | [`lattice-proc-ipc`](proc-ipc/README.md) | `latticed` ⇄ `latticed-proc` TLV codec and v1 messages. Frozen v1 |
| `proc-state` | [`lattice-proc-state`](proc-state/README.md) | `latticed-proc` journals and process table in shared-memory regions (D60) |
| `deck-core` | [`lattice-deck-core`](deck-core/README.md) | Deck host: worker links, pairing, instance replicas. No UI |
| `deck-ui` | [`lattice-deck-ui`](deck-ui/README.md) | NSH UI library: tokens, components, workspace, layouts (D39, D42) |

All six are exported. The only inner rule is `worker -> proc-ipc`: only the worker host speaks proc IPC v1 (trust boundary, [04-worker](../../docs/architecture/04-worker.md)). `proc-state` has no road inside `hosts`: only the frozen daemon uses it (`deny.toml`). The deck side has no road to `worker`, `proc-ipc` or `proc-state`.

## Design

- Out of the composite, `hosts` reaches the platform (`net`, `apps`) and `common`. `deny.toml` narrows that road per crate: for example `lattice-control` never reaches `lattice-transport`, and only the two node hosts and the binaries `lattice`, `latticed` and `lattice-deck` use `lattice-files`.
- Shared mutable state is forbidden: each host's state has one owner task ([.rules/architecture.md](../../.rules/architecture.md) › Ownership: no locks).
- Owner docs: [04-worker](../../docs/architecture/04-worker.md), [05-deck](../../docs/architecture/05-deck.md), [02-sync](../../docs/architecture/02-sync.md).
