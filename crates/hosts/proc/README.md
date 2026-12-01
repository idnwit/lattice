# proc

The frozen process daemon's libraries: proc IPC v1 between `latticed` and `latticed-proc`, and the regions that hold the daemon's journals.

A composite inside [`hosts`](../README.md) ([BRICKIE.md](../../../BRICKIE.md)). Everything here is linked into `latticed-proc`, which never restarts and upgrades in place (D60), so every crate stays small, std-only or `rustix`-only, and changes rarely. The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in hosts/proc` prints it.

## Responsibilities

- The byte layer of proc IPC: frames and TLV fields.
- The v1 messages, the ids both daemons share, the runtime dir and the socket path.
- The daemon's journals and process table in shared-memory regions that survive `execve`.

Not responsible for:

- Socket I/O, PTYs, children and fan-out: `latticed-proc` (server) and the worker host (client) own them.
- Anything that may change without bumping `latticed-proc`'s own version: every change here raises it ([14-proc-state](../../../docs/architecture/14-proc-state.md) rules 20–22, `scripts/check-proc-version.sh`).

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `wire` | [`lattice-proc-wire`](wire/README.md) | Frames and TLV fields: incremental decoder, payload builder and reader. Knows no message |
| `ipc` | [`lattice-proc-ipc`](ipc/README.md) | v1 requests and replies, shared ids, runtime dir and socket path. Frozen v1 |
| `state` | [`lattice-proc-state`](state/README.md) | Journals and process table in fixed shared-memory regions (D60) |

All three are exported; `wire` too, although only `ipc` depends on it, because brickie checks an edge against the crate that defines an item, and the frame types its users reach through `ipc` are defined in `wire`. The only inner rule is `ipc -> wire`; `state` uses no sibling. `ipc` re-exports the frame types, so its users link `ipc` only. Who may use which crate is narrower than the exports: only `latticed-proc` and the worker host reach this composite, the worker host only `ipc`, and only `latticed-proc` uses `state` (`deny.toml` wrappers, `scripts/check-proc-deps.sh`; [.rules/architecture.md](../../../.rules/architecture.md) › Source-side checks).

## Design

- Each crate has its own line budget, tests excluded ([.rules/architecture.md](../../../.rules/architecture.md) › Budgets; `scripts/check-budgets.sh`).
- The v1 wire is frozen: golden fixtures in `ipc/tests/fixtures` are never regenerated.
- Owner docs: [04-worker](../../../docs/architecture/04-worker.md) › Local IPC, [14-proc-state](../../../docs/architecture/14-proc-state.md).
