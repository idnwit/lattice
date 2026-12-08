# common

Shared base: node identity, synced state types, private data dirs.

A library composite at L0 tagged `base` ([BRICKIE.md](../../BRICKIE.md)). Every library composite, the `bin` leaves and the relay may reach it; the frozen `latticed-proc` does not. It reaches nothing else in the workspace. The graph lives in [`brickie.toml`](brickie.toml); `brickie design show --in common` prints it.

## Responsibilities

- Node identity: the `NodeId` and the ed25519 node key; sign, verify, encode.
- Synced state types: `Value`, `Map`, `List`, the `Synced` trait, draft, commit, rollback, apply, revisions.
- Private data dirs: the exclusive dir lock and atomic file writes under it.

Not responsible for:

- Networking, runtimes or sockets: contract and base crates never depend on `tokio`, `quinn` or sockets ([.rules/architecture.md](../../.rules/architecture.md) rule 3).
- Where keys and files live on disk: the binaries and hosts choose the paths ([specs/01-pairing](../../docs/specs/core/01-connectivity.md) › Files).

## Children

| Child | Crate | Responsibility |
|---|---|---|
| `key` | [`lattice-key`](key/README.md) | `NodeId` and node key (ed25519): sign, verify, encode. No I/O |
| `state` | [`lattice-state`](state/README.md) | Synced types, draft, commit, rollback, apply, revisions. No I/O |
| `state-macros` | [`lattice-state-macros`](state-macros/README.md) | Proc macro `#[derive(Synced)]` for state structs |
| `files` | [`lattice-files`](files/README.md) | Exclusive dir lock (`flock`) and atomic file writes under it |

All four are exported. The only inner rule is `state -> state-macros`: `lattice_state::Synced` re-exports the derive.

## Design

- Synced state and deltas: [02-sync](../../docs/architecture/02-sync.md), [06-apps](../../docs/architecture/06-apps.md).
- Node identity: [03-identity-security](../../docs/architecture/03-identity-security.md).
- Data-dir rules: [specs/11-control-socket](../../docs/specs/core/00-system-model.md) rules 1–2, [specs/10-settings](../../docs/specs/features/settings.md) rule 34.
