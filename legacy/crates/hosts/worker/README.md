# lattice-worker

The worker host: what `latticed` runs between the network and the PTYs.

## Responsibilities

- Talks to the frozen `latticed-proc` over the local IPC socket ([`ProcClient`]).
- Runs one app runner per instance ([`AppsRunner`]): packages, instances, journals, effects,
  delta queues.
- Publishes `worker/apps` and each instance's `inst/<iid>/state` ([`WorkerStream`]).
- Serves deck connections that arrive through `lattice_transport::Transport` ([`WorkerHost`]).
- Decides which NodeIds may connect: the `worker/decks` file, followed by one task and written
  by merge ([`PeerPolicy`], [`AllowlistFollower`], [`Allowlist`], [`DecksFile`]).
- Runs the worker side of pairing: [`Pairing`] holds the one open pairing, [`serve_pairing`] serves a deck that connects with its connect info (`lattice pair`, D66).
- Owns the shared UI tree, worker → workspace → session → tab → slot ([`UiTree`]), its
  actions ([`Action`]) and its file `worker/workspaces.toml` ([`UiStore`]); 02-sync.md ›
  Shared UI state (proposed). Not yet served as the `worker/workspaces` stream.

Not responsible for:

- The transport itself. It never names `quinn`: `latticed` passes the concrete transport in.
- Shipping apps (D44). A `create` naming a missing package makes it ask the deck
  (`BlobRequest` → `Blob`), verify the hash, and install it through the [`PackageLoader`]
  `latticed` passes (WASM runners via `lattice-wasm`).
- Process state. Restore reads only journals in `latticed-proc`
  (`docs/architecture/06-apps.md` › Design philosophy).
- Hook ingestion and files: not implemented.

## Design

Owner specs: `docs/architecture/04-worker.md` and `docs/architecture/02-sync.md`; pairing in
`docs/specs/core/01-connectivity.md`.

| Item | Role |
|---|---|
| [`WorkerHost`] | Accept loop; one task per deck connection. |
| [`PeerSession`] | Sans-IO handler of one deck's sync messages; emits [`SessionEffect`]s. |
| [`ProcClient`] | Async IPC client for `latticed-proc`; [`ProcClient::runtime_dir`] is where its socket lives. |
| [`AppsRunner`] | Packages, instances, journals, effects ([`AppsEffect`]), delta queues. |
| [`BootEpoch`] | A boot's first version. |
| [`Installed`], [`PackageLoader`] | How a package a deck sends becomes runnable. |
| [`WorkerStream`] | `worker/apps` and `inst/<iid>/state`. |
| [`PeerPolicy`], [`AllowlistFollower`], [`Allowlist`], [`DecksFile`] | Which NodeIds may connect. |
| [`Pairing`], [`serve_pairing`], [`PairDeny`] | Worker side of pairing: the open pairing and its per-connection handler. |
| [`UiTree`], [`Action`], [`Layout`], [`UiStore`] | Shared UI tree: sans-IO core, actions, one layout per tab, the TOML file. |

## Usage

```rust,no_run
# async fn run<T: lattice_transport::Transport + 'static>(
#     transport: T,
#     loader: lattice_worker::PackageLoader,
# ) -> Result<(), lattice_worker::WorkerError> {
use lattice_worker::{AppsRunner, BootEpoch, PeerPolicy, ProcClient, WorkerHost};

let proc = ProcClient::connect("/run/user/1000/lattice/proc.sock".as_ref()).await?;
// No app yet: packages come from the cache (`install`) or from decks (`loader`).
let apps = AppsRunner::new(BootEpoch::from_unix_millis(1_700_000_000_000));
WorkerHost::new(transport, proc, PeerPolicy::allow_list(Vec::new()), apps, loader).run().await
# }
```

## Errors

- [`WorkerError`]: `Proc` (socket failed or closed), `Ipc` (frame not parsed), `Transport`.
  [`WorkerError::code`] gives a stable code (`worker.proc`, or the inner error's code).
- [`PairDeny`]: why a pair request was refused (`pair.not_open`, `pair.wrong_pairing`,
  `pair.bad_mac`). The deck sees only a close; the code is for logs.

- [`UiError`]: a refused tree action (`workspace.not_found`, `session.not_found`,
  `tab.not_found`, `proc.not_found`, `layout.invalid`, `ui.invalid_name`, `ui.invalid_folder`,
  `ui.bad_index`, `ui.not_empty`). [`UiFileError`]: `ui.io`, `ui.parse`, `ui.schema`, `ui.invalid`,
  `ui.encode`. [`StoreError`] is either.

None of these errors holds secrets or peer bytes.
