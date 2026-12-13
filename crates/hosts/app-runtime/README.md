# lattice-app-runtime

Worker app runtime: the composition that turns provisioned packages into
running instances. It owns one `lattice-package-service::PackageService`
over the worker package cache, one `lattice-app-service::AppService` over
the worker `AppHost`, the `WasmEngine` that compiles runners, and the
worker `/workspace` owner of `lattice-workspace-owner`. Packages
a deck offers through `pkg.inventory` reach the cache through `pkg.get`;
every change of the available set reconciles the host (PP-12 through PP-15,
IM-15 through IM-17).

It owns no socket, task, thread, or clock: the caller runs the driver
futures it returns and passes `now` into `pump`, as both services expect.

## Interface

- `WorkerRuntime::new(cache, engine)` builds the runtime over an opened
  `PackageCache`. Nothing runs before a deck offers its inventory, and the
  workspace starts empty. Construction fails with `RuntimeError` when the
  host cannot register its streams or the random source fails.
  `with_entropy(cache, engine, entropy)` injects the random source of the
  `/instances`, `/workspace`, and reconcile incarnations (SP-73): every
  runtime is a fresh owner lifetime, so a restarted worker serves each
  stream under a fresh incarnation (SP-88, LD-14).
- `register_schema(app_id, StateSchema)` names an app's state schema; an
  app without one serves schema version 1 with no validator (ID-27,
  SP-118).
- `with_projects(store, probe)` serves a loaded `ProjectStore`: `/projects`
  by snapshot under a fresh incarnation (PJ-41, SP-123) and
  `project.create`; its ids become the project set.
- `set_projects(set)` replaces the worker project set used by pane
  creation, project-mode reconciliation, and workspace validation; tests
  without a store seed a fixture project (ROADMAP R5).
- `register(router, deck)` installs `pkg.inventory`, `pkg.get`, the `app`
  intent prefix, `instance.create`, `instance.close`, and the four
  `workspace.*` methods for calls from `deck`. `accept_sync(channel)`
  returns the sync channel driver, which serves `/instances`, every
  instance state stream, and `/workspace`.
- `pump(now)` answers `pkg` calls and applies fetch results, reconciles when
  the available set changed, then answers intents, instance calls, and sync
  traffic. Its `RuntimePump::packages.fetch` is the next `pkg.get` to run
  through `fetch_task(conn, fetch)`.
- `ready().await` is the cancel-safe wakeup for traffic, local host
  mutation, and a deferred reconcile retry; it needs a tokio timer for the
  fetch deadline (PKR-17) and the retry.

## Workspace

| Step | Rule |
|---|---|
| Non-canonical request | Reset in the handler; the owner never sees it (WSR-16) |
| Queue | `WORKSPACE_RPC_QUEUE_LEN` (16) calls between handlers and the owner; one pump answers at most that many |
| Validation | `WorkspaceOwner::handle` against the committed `/instances` root and the `set_projects` set (WSPC-33, IR-21) |
| Commit | One batch per applied action on the host's sync owner; a failed commit resets the call (RPC-19) |
| Detach of the last placement | `AppHost::last_placement_closed`: a pane instance closes, its record and state stream retire, its package stays (IM-12, IM-22, PP-21); the detach is the only IM-12 source |
| Answer | Released after the pump routes the commit, even when routing fails (WSR-19) |

`/workspace` registers at the first draw of the random source and
is memory-only (SP-88). TBD: is it durable across a `latticed` restart?
That is the open owner question of `docs/specs/operations/05-latticed.md`.

## Projects

`ProjectStore::load(data_dir)` reads `PRJ_STORE_FILE` (`projects.toml`),
one `[[projects]]` table per record with `id`, `name`, and `folder`. An
absent file is an empty map (PJ-43). It reads at most
`PRJ_STORE_MAX_BYTES` (PJ-44). A file that is larger, unreadable, does not
parse, holds a duplicate id, or fails `validate_projects_v1` is a
`ProjectStoreError` and the worker stops (PJ-42).

`project.create` decodes and checks rows 2 to 5 of PJR-9 in the call's
own handler; the folder checks go through the caller's `FolderProbe`,
which reads the disk off the owner loop, for instance `canonical_dir` on a
blocking pool bounded by `PRJ_FOLDER_CHECK_TIMEOUT` (PJR-12 to PJR-14). A
slow folder therefore holds only its own call. Calls that pass queue for
the owner's atomic step (PJR-10), which checks row 6: it needs the
configured worker roots of FS-10, an open owner question, so until it is
decided every folder is denied (PJ-31) and no call writes the store yet.
The atomic store write (PJ-38 to PJ-40) and row 7 land with the roots.

## Reconciliation

```mermaid
flowchart LR
    offer["pkg.inventory"] --> desired["desired inventory"]
    fetch["pkg.get + verified install"] --> cache["worker cache"]
    desired --> available["available = desired and cached"]
    cache --> available
    available --> wiring["wiring: decode, compile runner"]
    wiring --> reconcile["AppHost::reconcile"]
```

| Package | Wiring | Rule |
|---|---|---|
| Desired and cached, runner compiles | Desired package with its schema | PP-10, IM-17 |
| Runner refused by the engine, such as an ungranted import | Desired package whose every instantiation fails with the compile error, so its instances end `failed` | WR-19, WA-2 |
| Unreadable or failing verification | Left out: unavailable | PP-10, PP-57 |
| Runner-less (`runner = "none"`) | Left out: the runner host cannot run it | IR open question |

- Each package is decoded and compiled once while it stays available.
- Selection among the wired packages is PP-17 through PP-19; the selected
  set is what `pkg.get` also serves (PP-50).
- Each scoped start or replace draws a fresh state-stream incarnation from
  the random source (SP-73, ID-37). When the source fails, the reconcile
  is deferred and `ready` wakes for its retry, the delay doubling from
  10 ms to 1 s.

## Usage

```rust,no_run
use lattice_app_runtime::WorkerRuntime;
use lattice_link_contract::NodeId;
use lattice_package_cache::{MemoryStore, PackageCache};
use lattice_reliable_contract::ReliableConn;
use lattice_rpc::{MethodRouter, RpcConn};
use lattice_wasm_engine::{EngineLimits, WasmEngine};

fn start<C: ReliableConn>(
    deck: NodeId,
    router: &mut MethodRouter<C::Send>,
) -> Result<WorkerRuntime<MemoryStore>, Box<dyn std::error::Error>>
where
    C::Send: 'static,
{
    let (cache, _discarded) = PackageCache::open(MemoryStore::new())?;
    let runtime = WorkerRuntime::new(cache, WasmEngine::new(EngineLimits::default())?)?;
    runtime.register(router, deck);
    // Owner loop: `runtime.ready().await`, then `runtime.pump(now)?`; run
    // `runtime.fetch_task(conn_to_deck, fetch)` for each returned fetch and
    // `driver.serve()` for each accepted sync channel.
    Ok(runtime)
}
```

## Tests

`tests/` runs a real `lattice-deck-session` deck against the runtime over a
`lattice-reliable-memory` pair, with the committed demo and the test-only
sample package: pane lifecycle, crash isolation, the fail-closed grant
path, and provisioning through the runtime.
